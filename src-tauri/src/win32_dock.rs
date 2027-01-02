#[derive(Debug, Clone, Copy)]
pub struct PsWindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub rect: (i32, i32, i32, i32),
    pub minimized: bool,
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Arc, OnceLock};

    use super::PsWindowInfo;
    use crate::models::{DockMode, FollowAnchor};
    use tokio::sync::Notify;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, RECT,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, EnumWindows, FindWindowW, GetForegroundWindow, GetMessageW,
        GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage, EVENT_OBJECT_DESTROY,
        EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
        EVENT_SYSTEM_MINIMIZESTART, HWND_NOTOPMOST, HWND_TOPMOST, MSG, OBJID_WINDOW,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS,
    };

    static CACHED_PS_HWND: AtomicIsize = AtomicIsize::new(0);
    static CACHED_PS_PID: AtomicU32 = AtomicU32::new(0);
    static SINGLE_INSTANCE_MUTEX: AtomicIsize = AtomicIsize::new(0);
    static HOOK_NOTIFY: OnceLock<Arc<Notify>> = OnceLock::new();

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn win_event_proc(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        _id_child: i32,
        _id_event_thread: u32,
        _time: u32,
    ) {
        if id_object != OBJID_WINDOW.0 {
            return;
        }
        let tracked = CACHED_PS_HWND.load(Ordering::Relaxed);
        let interesting = match event {
            EVENT_SYSTEM_FOREGROUND => true,
            EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND => {
                tracked == 0 || hwnd.0 as isize == tracked
            }
            EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_DESTROY => {
                tracked != 0 && hwnd.0 as isize == tracked
            }
            _ => false,
        };
        if interesting {
            if event == EVENT_OBJECT_DESTROY && hwnd.0 as isize == tracked {
                CACHED_PS_HWND.store(0, Ordering::Relaxed);
                CACHED_PS_PID.store(0, Ordering::Relaxed);
            }
            if let Some(notify) = HOOK_NOTIFY.get() {
                notify.notify_one();
            }
        }
    }

    /// 启动独立 Win32 消息泵线程挂载 SetWinEventHook：
    /// 60~144Hz 零延迟响应 PS 移动/缩放/最小化/切前台事件，闲时 0% CPU 唤醒
    pub fn start_win_event_hook(notify: Arc<Notify>) {
        if HOOK_NOTIFY.set(notify).is_err() {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("cb-win-event-hook".to_string())
            .spawn(|| unsafe {
                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                let h1 = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let h2 = SetWinEventHook(
                    EVENT_SYSTEM_MINIMIZESTART,
                    EVENT_SYSTEM_MINIMIZEEND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let h3 = SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );
                let h4 = SetWinEventHook(
                    EVENT_OBJECT_DESTROY,
                    EVENT_OBJECT_DESTROY,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                );

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                for h in [h1, h2, h3, h4] {
                    if !h.is_invalid() {
                        let _ = UnhookWinEvent(h);
                    }
                }
            });
    }

    /// 防止用户双开抢占本机桥接端口；若已有实例运行则将其窗口置前并返回 false
    pub fn acquire_single_instance() -> bool {
        let name = to_wide_null("Local\\CanvasBridgePS_SingleInstance_v1");
        unsafe {
            match CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
                Ok(handle) => {
                    if GetLastError() == ERROR_ALREADY_EXISTS {
                        let _ = CloseHandle(handle);
                        let title = to_wide_null("Canvas Bridge PS");
                        if let Ok(existing) = FindWindowW(None, PCWSTR(title.as_ptr())) {
                            if !existing.0.is_null() {
                                if IsIconic(existing).as_bool() {
                                    let _ = ShowWindow(existing, SW_RESTORE);
                                }
                                let _ = SetForegroundWindow(existing);
                            }
                        }
                        return false;
                    }
                    let prev = SINGLE_INSTANCE_MUTEX.swap(handle.0 as isize, Ordering::SeqCst);
                    if prev != 0 {
                        let _ = CloseHandle(HANDLE(prev as *mut core::ffi::c_void));
                    }
                    true
                }
                Err(_) => true,
            }
        }
    }

    fn process_exe_path(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if !ok || len == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    fn process_exe_name(pid: u32) -> Option<String> {
        process_exe_path(pid).and_then(|full| {
            full.rsplit(['\\', '/'])
                .next()
                .map(|s| s.to_ascii_lowercase())
        })
    }

    fn read_ps_info_from_hwnd(hwnd: HWND) -> Option<PsWindowInfo> {
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
                return None;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() {
                return None;
            }
            let w = (r.right - r.left) as i64;
            let h = (r.bottom - r.top) as i64;
            let minimized = IsIconic(hwnd).as_bool();
            if !minimized && (w < 400 || h < 300) {
                return None;
            }
            Some(PsWindowInfo {
                hwnd: hwnd.0 as isize,
                pid,
                rect: (r.left, r.top, r.right, r.bottom),
                minimized,
            })
        }
    }

    struct SearchCtx {
        best: Option<(i64, PsWindowInfo)>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        if let Some(exe) = process_exe_name(pid) {
            if exe == "photoshop.exe" || exe == "photoshopportable.exe" {
                let mut r = RECT::default();
                if GetWindowRect(hwnd, &mut r).is_ok() {
                    let w = (r.right - r.left) as i64;
                    let h = (r.bottom - r.top) as i64;
                    let area = w * h;
                    if w >= 400 && h >= 300 {
                        let minimized = IsIconic(hwnd).as_bool();
                        let info = PsWindowInfo {
                            hwnd: hwnd.0 as isize,
                            pid,
                            rect: (r.left, r.top, r.right, r.bottom),
                            minimized,
                        };
                        let replace = ctx.best.map(|(a, _)| area > a).unwrap_or(true);
                        if replace {
                            ctx.best = Some((area, info));
                        }
                    }
                }
            }
        }
        BOOL(1)
    }

    fn try_cached_photoshop_window() -> Option<PsWindowInfo> {
        let raw_hwnd = CACHED_PS_HWND.load(Ordering::Relaxed);
        let cached_pid = CACHED_PS_PID.load(Ordering::Relaxed);
        if raw_hwnd == 0 || cached_pid == 0 {
            return None;
        }
        let hwnd = HWND(raw_hwnd as *mut core::ffi::c_void);
        let info = read_ps_info_from_hwnd(hwnd)?;
        if info.pid != cached_pid {
            return None;
        }
        Some(info)
    }

    /// 零 OpenProcess 快速路径：优先按 Photoshop 主窗口类名直查
    fn try_find_by_class() -> Option<PsWindowInfo> {
        let cls = to_wide_null("Photoshop");
        let hwnd = unsafe { FindWindowW(PCWSTR(cls.as_ptr()), None).ok()? };
        if hwnd.0.is_null() {
            return None;
        }
        read_ps_info_from_hwnd(hwnd)
    }

    pub fn find_photoshop_window() -> Option<PsWindowInfo> {
        find_photoshop_window_opts(true)
    }

    pub fn find_photoshop_window_opts(allow_full_enum: bool) -> Option<PsWindowInfo> {
        if let Some(cached) = try_cached_photoshop_window() {
            return Some(cached);
        }
        if let Some(fast) = try_find_by_class() {
            CACHED_PS_HWND.store(fast.hwnd, Ordering::Relaxed);
            CACHED_PS_PID.store(fast.pid, Ordering::Relaxed);
            return Some(fast);
        }
        if !allow_full_enum {
            return None;
        }
        let mut ctx = SearchCtx { best: None };
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut SearchCtx as isize));
        }
        if let Some((_, info)) = ctx.best {
            CACHED_PS_HWND.store(info.hwnd, Ordering::Relaxed);
            CACHED_PS_PID.store(info.pid, Ordering::Relaxed);
            Some(info)
        } else {
            CACHED_PS_HWND.store(0, Ordering::Relaxed);
            CACHED_PS_PID.store(0, Ordering::Relaxed);
            None
        }
    }

    pub fn photoshop_exe_path() -> Option<String> {
        let ps = find_photoshop_window()?;
        process_exe_path(ps.pid)
    }

    fn set_topmost(hwnd_raw: isize, topmost: bool) {
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let insert_after = if topmost {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            let _ = SetWindowPos(
                hwnd,
                Some(insert_after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn clamp_to_monitor_work_area(
        ps_hwnd: HWND,
        mut x: i32,
        mut y: i32,
        mut w: i32,
        mut h: i32,
    ) -> (i32, i32, i32, i32) {
        unsafe {
            let hmon = MonitorFromWindow(ps_hwnd, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_invalid() {
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let work = mi.rcWork;
                    let work_w = (work.right - work.left).max(340);
                    let work_h = (work.bottom - work.top).max(480);
                    w = w.clamp(340.min(work_w), work_w);
                    h = h.clamp(480.min(work_h), work_h);
                    let max_x = (work.right - w).max(work.left);
                    let max_y = (work.bottom - h).max(work.top);
                    x = x.clamp(work.left, max_x);
                    y = y.clamp(work.top, max_y);
                }
            }
        }
        (x, y, w, h)
    }

    pub fn get_window_rect(hwnd_raw: isize) -> Option<(i32, i32, i32, i32)> {
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() {
                Some((r.left, r.top, r.right, r.bottom))
            } else {
                None
            }
        }
    }

    /// 计算当前伴侣窗口相对于 Photoshop 窗口的比例锚点
    pub fn compute_relative_anchor(our_hwnd_raw: isize) -> Result<FollowAnchor, String> {
        let ps = find_photoshop_window()
            .ok_or_else(|| "未检测到运行中的 Photoshop 窗口，请先打开 Photoshop".to_string())?;
        if ps.minimized {
            return Err("Photoshop 当前已最小化，请先恢复窗口再锁定位置".to_string());
        }
        let our = get_window_rect(our_hwnd_raw)
            .ok_or_else(|| "无法读取伴侣窗口位置与尺寸".to_string())?;
        let ps_w = (ps.rect.2 - ps.rect.0).max(400) as f64;
        let ps_h = (ps.rect.3 - ps.rect.1).max(300) as f64;
        let our_w = (our.2 - our.0).max(340) as f64;
        let our_h = (our.3 - our.1).max(480) as f64;
        Ok(FollowAnchor {
            rx: ((our.0 - ps.rect.0) as f64 / ps_w).clamp(-0.5, 1.5),
            ry: ((our.1 - ps.rect.1) as f64 / ps_h).clamp(-0.5, 1.5),
            rw: (our_w / ps_w).clamp(0.12, 1.0),
            rh: (our_h / ps_h).clamp(0.2, 1.0),
        })
    }

    /// 按相对比例把伴侣窗口定位并缩放到 PS 窗口的对应锚点位置，返回实际应用的矩形
    pub fn apply_relative_anchor(
        our_hwnd_raw: isize,
        ps: PsWindowInfo,
        anchor: &FollowAnchor,
        keep_topmost: bool,
    ) -> Option<(i32, i32, i32, i32)> {
        let ps_w = (ps.rect.2 - ps.rect.0).max(400) as f64;
        let ps_h = (ps.rect.3 - ps.rect.1).max(300) as f64;
        let raw_x = ps.rect.0 + (anchor.rx * ps_w).round() as i32;
        let raw_y = ps.rect.1 + (anchor.ry * ps_h).round() as i32;
        let raw_w = (anchor.rw * ps_w).round() as i32;
        let raw_h = (anchor.rh * ps_h).round() as i32;
        let ps_hwnd = HWND(ps.hwnd as *mut core::ffi::c_void);
        let (x, y, w, h) = clamp_to_monitor_work_area(ps_hwnd, raw_x, raw_y, raw_w, raw_h);
        unsafe {
            let our_hwnd = HWND(our_hwnd_raw as *mut core::ffi::c_void);
            let (insert_after, flags) = if keep_topmost {
                (Some(HWND_TOPMOST), SWP_NOACTIVATE)
            } else {
                (None, SWP_NOACTIVATE | SWP_NOZORDER)
            };
            let _ = SetWindowPos(our_hwnd, insert_after, x, y, w, h, flags);
        }
        get_window_rect(our_hwnd_raw).or(Some((x, y, x + w, y + h)))
    }

    pub fn snap_to_photoshop(our_hwnd_raw: isize, keep_topmost: bool) -> Result<(), String> {
        let ps =
            find_photoshop_window().ok_or_else(|| "未检测到运行中的 Photoshop 窗口".to_string())?;
        if ps.minimized {
            return Err("Photoshop 当前已最小化".to_string());
        }
        unsafe {
            let our_hwnd = HWND(our_hwnd_raw as *mut core::ffi::c_void);
            let ps_hwnd = HWND(ps.hwnd as *mut core::ffi::c_void);
            let mut our_rect = RECT::default();
            if GetWindowRect(our_hwnd, &mut our_rect).is_err() {
                return Err("无法读取伴侣窗口尺寸".to_string());
            }
            let our_w = (our_rect.right - our_rect.left).max(340);
            let ps_h = (ps.rect.3 - ps.rect.1).max(480);
            let raw_h = (ps_h - 84).max(480);
            let raw_x = ps.rect.2 - our_w - 14;
            let raw_y = ps.rect.1 + 52;
            let (target_x, target_y, target_w, target_h) =
                clamp_to_monitor_work_area(ps_hwnd, raw_x, raw_y, our_w, raw_h);

            let (insert_after, flags) = if keep_topmost {
                (Some(HWND_TOPMOST), SWP_NOACTIVATE)
            } else {
                (None, SWP_NOACTIVATE | SWP_NOZORDER)
            };
            let _ = SetWindowPos(
                our_hwnd,
                insert_after,
                target_x,
                target_y,
                target_w,
                target_h,
                flags,
            );
        }
        Ok(())
    }

    #[derive(Default)]
    pub struct DockSyncTracker {
        pub last_ps_rect: Option<(i32, i32, i32, i32)>,
        pub last_topmost: Option<bool>,
        pub last_our_rect: Option<(i32, i32, i32, i32)>,
        pub was_following: bool,
    }

    /// 同步置顶状态、相对锚点比例跟随或右边缘贴边；若用户在锁定模式下主动拖动/缩放了窗口，返回新锚点
    pub fn sync_dock_state(
        our_hwnd_raw: isize,
        mode: &DockMode,
        auto_snap: bool,
        follow_anchor_enabled: bool,
        anchor: Option<&FollowAnchor>,
        allow_full_enum: bool,
        tracker: &mut DockSyncTracker,
    ) -> (bool, Option<FollowAnchor>) {
        let ps_opt = find_photoshop_window_opts(allow_full_enum);
        let our_pid = unsafe { GetCurrentProcessId() };

        let want_topmost = match mode {
            DockMode::AlwaysOnTop => true,
            DockMode::Normal => false,
            DockMode::SmartPsTop => {
                if let Some(ps) = ps_opt {
                    if ps.minimized {
                        false
                    } else {
                        let fg = unsafe { GetForegroundWindow() };
                        let mut fg_pid: u32 = 0;
                        unsafe {
                            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
                        }
                        fg_pid == ps.pid || fg_pid == our_pid
                    }
                } else {
                    false
                }
            }
        };

        if tracker.last_topmost != Some(want_topmost) {
            set_topmost(our_hwnd_raw, want_topmost);
            tracker.last_topmost = Some(want_topmost);
        }

        let mut updated_anchor: Option<FollowAnchor> = None;

        if follow_anchor_enabled {
            if let (Some(ps), Some(anc)) = (ps_opt, anchor) {
                if !ps.minimized {
                    let ps_changed = tracker.last_ps_rect != Some(ps.rect);
                    let just_enabled = !tracker.was_following;
                    if just_enabled || ps_changed {
                        if let Some(applied) =
                            apply_relative_anchor(our_hwnd_raw, ps, anc, want_topmost)
                        {
                            tracker.last_our_rect = Some(applied);
                        }
                        tracker.last_ps_rect = Some(ps.rect);
                    } else if let Some(cur_our) = get_window_rect(our_hwnd_raw) {
                        if let Some(prev_our) = tracker.last_our_rect {
                            let moved = (cur_our.0 - prev_our.0).abs() > 2
                                || (cur_our.1 - prev_our.1).abs() > 2
                                || (cur_our.2 - prev_our.2).abs() > 2
                                || (cur_our.3 - prev_our.3).abs() > 2;
                            if moved {
                                if let Ok(new_anc) = compute_relative_anchor(our_hwnd_raw) {
                                    updated_anchor = Some(new_anc);
                                }
                                tracker.last_our_rect = Some(cur_our);
                            }
                        } else {
                            tracker.last_our_rect = Some(cur_our);
                        }
                    }
                }
            }
            tracker.was_following = true;
        } else {
            tracker.was_following = false;
            tracker.last_our_rect = None;
            if auto_snap {
                if let Some(ps) = ps_opt {
                    if !ps.minimized && tracker.last_ps_rect != Some(ps.rect) {
                        let _ = snap_to_photoshop(our_hwnd_raw, want_topmost);
                        tracker.last_ps_rect = Some(ps.rect);
                    }
                }
            }
        }

        (ps_opt.is_some(), updated_anchor)
    }

    pub fn focus_photoshop() -> bool {
        if let Some(ps) = find_photoshop_window() {
            unsafe {
                let hwnd = HWND(ps.hwnd as *mut core::ffi::c_void);
                return SetForegroundWindow(hwnd).as_bool();
            }
        }
        false
    }
}

#[cfg(not(windows))]
mod imp {
    use std::sync::Arc;
    use tokio::sync::Notify;

    use super::PsWindowInfo;
    use crate::models::{DockMode, FollowAnchor};

    #[derive(Default)]
    pub struct DockSyncTracker {
        pub last_ps_rect: Option<(i32, i32, i32, i32)>,
        pub last_topmost: Option<bool>,
        pub last_our_rect: Option<(i32, i32, i32, i32)>,
        pub was_following: bool,
    }

    pub fn start_win_event_hook(_notify: Arc<Notify>) {}
    pub fn acquire_single_instance() -> bool {
        true
    }
    pub fn find_photoshop_window() -> Option<PsWindowInfo> {
        None
    }
    pub fn find_photoshop_window_opts(_allow_full_enum: bool) -> Option<PsWindowInfo> {
        None
    }
    pub fn photoshop_exe_path() -> Option<String> {
        None
    }
    pub fn compute_relative_anchor(_our_hwnd: isize) -> Result<FollowAnchor, String> {
        Err("仅 Windows 支持相对位置锁定跟随".to_string())
    }
    pub fn snap_to_photoshop(_our_hwnd: isize, _keep_topmost: bool) -> Result<(), String> {
        Err("仅 Windows 支持贴边吸附".to_string())
    }
    pub fn sync_dock_state(
        _our_hwnd: isize,
        _mode: &DockMode,
        _auto_snap: bool,
        _follow_anchor_enabled: bool,
        _anchor: Option<&FollowAnchor>,
        _allow_full_enum: bool,
        _tracker: &mut DockSyncTracker,
    ) -> (bool, Option<FollowAnchor>) {
        (false, None)
    }
    pub fn focus_photoshop() -> bool {
        false
    }
}

pub use imp::{
    acquire_single_instance, compute_relative_anchor, find_photoshop_window, focus_photoshop,
    photoshop_exe_path, snap_to_photoshop, start_win_event_hook, sync_dock_state, DockSyncTracker,
};
