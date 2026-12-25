#[derive(Debug, Clone, Copy)]
pub struct PsWindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub rect: (i32, i32, i32, i32),
    pub minimized: bool,
}

#[cfg(windows)]
mod imp {
    use super::PsWindowInfo;
    use crate::models::DockMode;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT};
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetForegroundWindow, SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };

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
            full.rsplit(['\\', '/']).next().map(|s| s.to_ascii_lowercase())
        })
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

    pub fn find_photoshop_window() -> Option<PsWindowInfo> {
        let mut ctx = SearchCtx { best: None };
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut SearchCtx as isize));
        }
        ctx.best.map(|(_, info)| info)
    }

    pub fn photoshop_exe_path() -> Option<String> {
        let ps = find_photoshop_window()?;
        process_exe_path(ps.pid)
    }

    fn set_topmost(hwnd_raw: isize, topmost: bool) {
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let insert_after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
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

    pub fn snap_to_photoshop(our_hwnd_raw: isize) -> Result<(), String> {
        let ps = find_photoshop_window().ok_or_else(|| "未检测到运行中的 Photoshop 窗口".to_string())?;
        if ps.minimized {
            return Err("Photoshop 当前已最小化".to_string());
        }
        unsafe {
            let our_hwnd = HWND(our_hwnd_raw as *mut core::ffi::c_void);
            let mut our_rect = RECT::default();
            if GetWindowRect(our_hwnd, &mut our_rect).is_err() {
                return Err("无法读取伴侣窗口尺寸".to_string());
            }
            let our_w = (our_rect.right - our_rect.left).max(340);
            let ps_h = (ps.rect.3 - ps.rect.1).max(480);
            let target_h = (ps_h - 84).max(480);
            let target_x = ps.rect.2 - our_w - 14;
            let target_y = ps.rect.1 + 52;
            let _ = SetWindowPos(
                our_hwnd,
                Some(HWND_TOPMOST),
                target_x,
                target_y,
                our_w,
                target_h,
                SWP_NOACTIVATE,
            );
        }
        Ok(())
    }

    pub fn sync_dock_state(
        our_hwnd_raw: isize,
        mode: &DockMode,
        auto_snap: bool,
        last_ps_rect: &mut Option<(i32, i32, i32, i32)>,
        last_topmost: &mut Option<bool>,
    ) -> bool {
        let ps_opt = find_photoshop_window();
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

        if *last_topmost != Some(want_topmost) {
            set_topmost(our_hwnd_raw, want_topmost);
            *last_topmost = Some(want_topmost);
        }

        if auto_snap {
            if let Some(ps) = ps_opt {
                if !ps.minimized && *last_ps_rect != Some(ps.rect) {
                    let _ = snap_to_photoshop(our_hwnd_raw);
                    *last_ps_rect = Some(ps.rect);
                }
            }
        }

        ps_opt.is_some()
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
    use super::PsWindowInfo;
    use crate::models::DockMode;

    pub fn find_photoshop_window() -> Option<PsWindowInfo> {
        None
    }
    pub fn photoshop_exe_path() -> Option<String> {
        None
    }
    pub fn snap_to_photoshop(_our_hwnd: isize) -> Result<(), String> {
        Err("仅 Windows 支持贴边吸附".to_string())
    }
    pub fn sync_dock_state(
        _our_hwnd: isize,
        _mode: &DockMode,
        _auto_snap: bool,
        _last_ps_rect: &mut Option<(i32, i32, i32, i32)>,
        _last_topmost: &mut Option<bool>,
    ) -> bool {
        false
    }
    pub fn focus_photoshop() -> bool {
        false
    }
}

pub use imp::{
    find_photoshop_window, focus_photoshop, photoshop_exe_path, snap_to_photoshop,
    sync_dock_state,
};
