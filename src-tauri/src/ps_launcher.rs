use crate::models::{AppSettings, LaunchPsResult, PhotoshopInstallation};
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const ALLOWED_EXTS: &[&str] = &["exe", "lnk", "bat", "cmd"];

pub fn clean_user_path(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim()
        .to_string()
}

fn normalize_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn validate_launcher_path(raw: &str) -> Result<PathBuf> {
    let clean = clean_user_path(raw);
    if clean.is_empty() {
        return Err(anyhow!("请先选择或填写 Photoshop 启动程序路径"));
    }
    let path = PathBuf::from(&clean);
    if !path.is_file() {
        return Err(anyhow!("找不到指定启动文件：{}", clean));
    }
    let ext = ext_lower(&path);
    if !ALLOWED_EXTS.contains(&ext.as_str()) {
        return Err(anyhow!(
            "仅支持 .exe、.lnk、.bat、.cmd 启动文件（当前为 .{}）",
            if ext.is_empty() { "无扩展名" } else { &ext }
        ));
    }
    Ok(path)
}

fn extract_year_tag(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    for i in 0..=bytes.len() - 4 {
        if bytes[i] == b'2'
            && bytes[i + 1] == b'0'
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
        {
            let before_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let after_ok = i + 4 == bytes.len() || !bytes[i + 4].is_ascii_digit();
            if before_ok && after_ok {
                let s = &text[i..i + 4];
                if let Ok(year) = s.parse::<u32>() {
                    if (2015..=2035).contains(&year) {
                        return Some(s.to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn derive_label(path: &Path, is_portable: bool) -> String {
    let ext = ext_lower(path);
    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Photoshop")
        .trim();
    let full_str = path.to_string_lossy();
    let hint_str = if is_portable && extract_year_tag(&full_str).is_none() {
        portable_inner_version_hint(path).unwrap_or_default()
    } else {
        String::new()
    };
    let combined = if hint_str.is_empty() {
        full_str.to_string()
    } else {
        format!("{} {}", full_str, hint_str)
    };
    let full_lower = combined.to_ascii_lowercase();

    if matches!(ext.as_str(), "bat" | "cmd") {
        return format!("{}（脚本）", file_stem);
    }
    if ext == "lnk" {
        return format!("{}（快捷方式）", file_stem);
    }

    let is_beta = full_lower.contains("beta");
    let year = extract_year_tag(&combined);

    let mut base = if is_beta {
        match year {
            Some(y) => format!("Photoshop {} (Beta)", y),
            None => "Photoshop (Beta)".to_string(),
        }
    } else if let Some(y) = year {
        format!("Photoshop {}", y)
    } else if !file_stem.eq_ignore_ascii_case("photoshop")
        && !file_stem.eq_ignore_ascii_case("photoshopportable")
    {
        file_stem.to_string()
    } else {
        // 尝试取上级目录名作为区分
        path.parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("app"))
            .unwrap_or_else(|| "Photoshop".to_string())
    };

    if is_portable && !base.contains("便携") {
        base.push_str("（便携版）");
    }
    base
}

fn looks_portable(path: &Path) -> bool {
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if file_name == "photoshopportable.exe" {
        return true;
    }
    let full = path.to_string_lossy().to_ascii_lowercase();
    full.contains("portable") || full.contains("便携") || full.contains("绿色")
}

/// 若给定 Photoshop.exe 位于便携版内部目录，向上查找外层 PhotoshopPortable.exe（兼容 App\Program Files\Adobe\Adobe Photoshop 20xx 等 5+ 层结构）
fn prefer_outer_portable_launcher(path: PathBuf) -> PathBuf {
    let mut cursor = path.parent();
    for _ in 0..8 {
        let Some(dir) = cursor else { break };
        let candidate = dir.join("PhotoshopPortable.exe");
        if candidate.is_file() {
            return candidate;
        }
        cursor = dir.parent();
    }
    path
}

/// 若外层便携版路径本身未带年份/Beta 标识，尝试从其 App 子目录探测真实版本名
fn portable_inner_version_hint(portable_exe: &Path) -> Option<String> {
    let root = portable_exe.parent()?;
    for rel in [
        "App\\Program Files\\Adobe",
        "App\\Program Files (x86)\\Adobe",
        "App\\Adobe",
        "App",
    ] {
        let dir = root.join(rel);
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let lower = name.to_ascii_lowercase();
                if lower.contains("photoshop") {
                    return Some(name);
                }
            }
        }
    }
    None
}

#[cfg(windows)]
mod win_detect {
    use super::*;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn query_reg_string(hkey: HKEY, value_name: Option<&str>) -> Option<String> {
        let wide_name = value_name.map(to_wide_null);
        let name_ptr = match &wide_name {
            Some(v) => PCWSTR(v.as_ptr()),
            None => PCWSTR::null(),
        };
        let mut kind = REG_VALUE_TYPE(0);
        let mut len: u32 = 0;
        let rc = unsafe {
            RegQueryValueExW(hkey, name_ptr, None, Some(&mut kind), None, Some(&mut len))
        };
        if rc.is_err() || len < 2 || (kind != REG_SZ && kind != REG_EXPAND_SZ) {
            return None;
        }
        let mut buf: Vec<u16> = vec![0u16; (len as usize + 1) / 2];
        let rc2 = unsafe {
            RegQueryValueExW(
                hkey,
                name_ptr,
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut len),
            )
        };
        if rc2.is_err() {
            return None;
        }
        while buf.last() == Some(&0) {
            buf.pop();
        }
        let s = String::from_utf16_lossy(&buf).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub fn scan_registry_photoshops() -> Vec<PathBuf> {
        let mut out = Vec::new();

        // 1. HKLM\SOFTWARE\Adobe\Photoshop\* -> ApplicationPath
        let root_sub = to_wide_null("SOFTWARE\\Adobe\\Photoshop");
        let mut hroot = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(root_sub.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hroot,
            )
        }
        .is_ok()
        {
            let mut idx: u32 = 0;
            loop {
                let mut name_buf = [0u16; 256];
                let mut name_len = name_buf.len() as u32;
                let res = unsafe {
                    RegEnumKeyExW(
                        hroot,
                        idx,
                        Some(PWSTR(name_buf.as_mut_ptr())),
                        &mut name_len,
                        None,
                        None,
                        None,
                        None,
                    )
                };
                if res.is_err() {
                    break;
                }
                idx += 1;
                let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let sub_w = to_wide_null(&sub_name);
                let mut hsub = HKEY::default();
                if unsafe {
                    RegOpenKeyExW(hroot, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hsub)
                }
                .is_ok()
                {
                    if let Some(app_dir) = query_reg_string(hsub, Some("ApplicationPath")) {
                        let exe = PathBuf::from(clean_user_path(&app_dir)).join("Photoshop.exe");
                        if exe.is_file() {
                            out.push(exe);
                        }
                    }
                    unsafe {
                        let _ = RegCloseKey(hsub);
                    }
                }
            }
            unsafe {
                let _ = RegCloseKey(hroot);
            }
        }

        // 2. HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\Photoshop.exe
        let app_paths =
            to_wide_null("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\Photoshop.exe");
        let mut happ = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(app_paths.as_ptr()),
                Some(0),
                KEY_READ,
                &mut happ,
            )
        }
        .is_ok()
        {
            if let Some(exe_str) = query_reg_string(happ, None) {
                let exe = PathBuf::from(clean_user_path(&exe_str));
                if exe.is_file() {
                    out.push(exe);
                }
            }
            unsafe {
                let _ = RegCloseKey(happ);
            }
        }

        out
    }

    pub fn scan_disk_photoshops() -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut standard = Vec::new();
        let mut portable = Vec::new();

        for letter in b'C'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", letter as char));
            if !root.exists() {
                continue;
            }

            // 标准 Adobe 目录
            for pf in [
                "Program Files\\Adobe",
                "Program Files (x86)\\Adobe",
                "Adobe",
            ] {
                let adobe_dir = root.join(pf);
                if let Ok(entries) = std::fs::read_dir(&adobe_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if !p.is_dir() {
                            continue;
                        }
                        let name = p
                            .file_name()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .unwrap_or_default();
                        if !name.contains("photoshop") {
                            continue;
                        }
                        let port_exe = p.join("PhotoshopPortable.exe");
                        if port_exe.is_file() {
                            portable.push(port_exe);
                            continue;
                        }
                        let exe = p.join("Photoshop.exe");
                        if exe.is_file() {
                            standard.push(exe);
                        }
                    }
                }
            }

            // 常见浅层便携版目录（深度最多 2 层，仅扫描名称相关的根目录避免卡顿）
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    let direct_portable = p.join("PhotoshopPortable.exe");
                    if direct_portable.is_file() {
                        portable.push(direct_portable);
                        continue;
                    }
                    if name.contains("photoshop") || name == "ps" {
                        let exe = p.join("Photoshop.exe");
                        if exe.is_file() {
                            if looks_portable(&exe) {
                                portable.push(exe);
                            } else {
                                standard.push(exe);
                            }
                            continue;
                        }
                    }
                    if matches!(
                        name.as_str(),
                        "software"
                            | "soft"
                            | "tools"
                            | "portable"
                            | "apps"
                            | "app"
                            | "green"
                            | "adobe"
                    ) || name.contains("软件")
                        || name.contains("工具")
                        || name.contains("photoshop")
                    {
                        if let Ok(sub_entries) = std::fs::read_dir(&p) {
                            for sub in sub_entries.flatten() {
                                let sp = sub.path();
                                if !sp.is_dir() {
                                    continue;
                                }
                                let sub_port = sp.join("PhotoshopPortable.exe");
                                if sub_port.is_file() {
                                    portable.push(sub_port);
                                    continue;
                                }
                                let sname = sp
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .map(|s| s.to_ascii_lowercase())
                                    .unwrap_or_default();
                                if sname.contains("photoshop") {
                                    let exe = sp.join("Photoshop.exe");
                                    if exe.is_file() {
                                        if looks_portable(&exe) {
                                            portable.push(exe);
                                        } else {
                                            standard.push(exe);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        (standard, portable)
    }
}

/// 若非自定义列表中的旧版 preferred_ps_path 指向便携版内层 Photoshop.exe，返回其外层便携启动器路径以便自动迁移
pub fn resolve_migrated_preferred_path(settings: &AppSettings) -> Option<String> {
    let raw = clean_user_path(&settings.preferred_ps_path);
    if raw.is_empty() {
        return None;
    }
    let p = PathBuf::from(&raw);
    let is_custom = settings
        .custom_ps_paths
        .iter()
        .any(|c| normalize_key(Path::new(&clean_user_path(c))) == normalize_key(&p));
    if is_custom {
        return None;
    }
    let resolved = prefer_outer_portable_launcher(p.clone());
    if normalize_key(&resolved) != normalize_key(&p) {
        Some(resolved.to_string_lossy().to_string())
    } else {
        None
    }
}

pub fn list_installations(settings: &AppSettings) -> Vec<PhotoshopInstallation> {
    let mut items: Vec<PhotoshopInstallation> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let running_raw = crate::win32_dock::photoshop_exe_path();
    let running_norm = running_raw
        .as_deref()
        .map(|s| normalize_key(&prefer_outer_portable_launcher(PathBuf::from(s))));

    let mut push_candidate =
        |raw_path: PathBuf, source: &str, force_portable: Option<bool>, keep_exact: bool| {
            let path = if keep_exact {
                raw_path
            } else {
                prefer_outer_portable_launcher(raw_path)
            };
            if !path.is_file() {
                return;
            }
            let ext = ext_lower(&path);
            if !ALLOWED_EXTS.contains(&ext.as_str()) {
                return;
            }
            let key = normalize_key(&path);
            if !seen.insert(key.clone()) {
                return;
            }
            let is_portable = force_portable.unwrap_or(false) || looks_portable(&path);
            let is_running = running_norm.as_deref() == Some(key.as_str());
            let label = derive_label(&path, is_portable);
            items.push(PhotoshopInstallation {
                path: path.to_string_lossy().to_string(),
                label,
                source: source.to_string(),
                is_portable,
                is_running,
            });
        };

    // 1. 用户手动配置/默认的路径（仅自定义列表中的特殊路径 keep_exact=true；自动探测保存的旧内层路径同步归并到外层便携启动器）
    if !settings.preferred_ps_path.trim().is_empty() {
        let p = PathBuf::from(clean_user_path(&settings.preferred_ps_path));
        let is_custom_list = settings
            .custom_ps_paths
            .iter()
            .any(|c| normalize_key(Path::new(&clean_user_path(c))) == normalize_key(&p));
        push_candidate(
            p,
            if is_custom_list { "custom" } else { "saved" },
            None,
            is_custom_list,
        );
    }
    for raw in &settings.custom_ps_paths {
        let clean = clean_user_path(raw);
        if !clean.is_empty() {
            push_candidate(PathBuf::from(clean), "custom", None, true);
        }
    }

    // 2. 当前运行中的 Photoshop
    if let Some(ref running) = running_raw {
        push_candidate(PathBuf::from(running), "running", None, false);
    }

    // 3. 注册表与常见磁盘扫描
    #[cfg(windows)]
    {
        for p in win_detect::scan_registry_photoshops() {
            push_candidate(p, "registry", Some(false), false);
        }
        let (std_paths, port_paths) = win_detect::scan_disk_photoshops();
        for p in std_paths {
            push_candidate(p, "disk", Some(false), false);
        }
        for p in port_paths {
            push_candidate(p, "portable", Some(true), false);
        }
    }

    items
}

pub fn launch_photoshop(raw_path: &str, force_new_if_running: bool) -> Result<LaunchPsResult> {
    let path = validate_launcher_path(raw_path)?;
    let is_portable = looks_portable(&path);
    let label = derive_label(&path, is_portable);
    let path_str = path.to_string_lossy().to_string();

    if !force_new_if_running {
        if let Some(running_exe) = crate::win32_dock::photoshop_exe_path() {
            let running_key =
                normalize_key(&prefer_outer_portable_launcher(PathBuf::from(&running_exe)));
            let target_key = normalize_key(&prefer_outer_portable_launcher(path.clone()));
            if running_key == target_key || crate::win32_dock::find_photoshop_window().is_some() {
                if running_key == target_key {
                    let _ = crate::win32_dock::focus_photoshop();
                    return Ok(LaunchPsResult {
                        status: "focused".to_string(),
                        path: path_str,
                        label,
                    });
                }
            }
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        use windows::core::{Interface, BSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IServiceProvider,
            CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::System::Variant::VARIANT;
        use windows::Win32::UI::Shell::{
            IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows,
            SID_STopLevelBrowser, ShellWindows, CSIDL_DESKTOP, SVGIO_BACKGROUND, SWC_DESKTOP,
            SWFO_NEEDDISPATCH,
        };
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        const CREATE_NO_WINDOW: u32 = 0x08000000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x01000000;

        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: isize,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }

        fn to_wide_null(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }

        /// 通过桌面 explorer.exe（ShellWindows -> IShellDispatch2::ShellExecute）启动目标程序：
        /// 与用户双击桌面图标完全一致，父进程为 explorer.exe，彻底脱离本程序进程树与 Windows Job Object，
        /// 避免关闭本工具或开发环境时误杀便携版 PhotoshopPortable.exe 导致下次弹出未正常关闭清理警告。
        fn shell_execute_via_desktop_explorer(
            file: &Path,
            work_dir: &Path,
        ) -> std::result::Result<(), String> {
            let file_str = file.to_string_lossy().to_string();
            let dir_str = work_dir.to_string_lossy().to_string();
            std::thread::spawn(move || unsafe {
                let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                let result = (|| -> std::result::Result<(), String> {
                    let sw: IShellWindows =
                        CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)
                            .map_err(|e| format!("CoCreateInstance(ShellWindows) 失败: {}", e))?;
                    let loc = VARIANT::from(CSIDL_DESKTOP as i32);
                    let empty = VARIANT::default();
                    let mut hwnd = 0i32;
                    let disp: IDispatch = sw
                        .FindWindowSW(&loc, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)
                        .map_err(|e| format!("FindWindowSW(SWC_DESKTOP) 失败: {}", e))?;
                    let sp: IServiceProvider = disp
                        .cast()
                        .map_err(|e| format!("cast IServiceProvider 失败: {}", e))?;
                    let browser: IShellBrowser = sp
                        .QueryService(&SID_STopLevelBrowser)
                        .map_err(|e| format!("QueryService(IShellBrowser) 失败: {}", e))?;
                    let view = browser
                        .QueryActiveShellView()
                        .map_err(|e| format!("QueryActiveShellView 失败: {}", e))?;
                    let bg_disp: IDispatch = view
                        .GetItemObject(SVGIO_BACKGROUND)
                        .map_err(|e| format!("GetItemObject(SVGIO_BACKGROUND) 失败: {}", e))?;
                    let folder_view: IShellFolderViewDual = bg_disp
                        .cast()
                        .map_err(|e| format!("cast IShellFolderViewDual 失败: {}", e))?;
                    let app_disp = folder_view
                        .Application()
                        .map_err(|e| format!("IShellFolderViewDual::Application 失败: {}", e))?;
                    let shell_dispatch: IShellDispatch2 = app_disp
                        .cast()
                        .map_err(|e| format!("cast IShellDispatch2 失败: {}", e))?;
                    shell_dispatch
                        .ShellExecute(
                            &BSTR::from(file_str.as_str()),
                            &VARIANT::default(),
                            &VARIANT::from(dir_str.as_str()),
                            &VARIANT::from("open"),
                            &VARIANT::from(SW_SHOWNORMAL.0),
                        )
                        .map_err(|e| format!("IShellDispatch2::ShellExecute 失败: {}", e))?;
                    Ok(())
                })();
                if hr.is_ok() {
                    CoUninitialize();
                }
                result
            })
            .join()
            .unwrap_or_else(|_| Err("桌面 Shell 启动线程异常".to_string()))
        }

        fn shell_open_direct(file: &Path, work_dir: &Path) -> std::result::Result<(), isize> {
            let file_buf = file.to_path_buf();
            let dir_buf = work_dir.to_path_buf();
            std::thread::spawn(move || unsafe {
                let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                let op = to_wide_null("open");
                let f = to_wide_null(&file_buf.to_string_lossy());
                let dir = to_wide_null(&dir_buf.to_string_lossy());
                let ret = ShellExecuteW(
                    0,
                    op.as_ptr(),
                    f.as_ptr(),
                    std::ptr::null(),
                    dir.as_ptr(),
                    SW_SHOWNORMAL.0,
                );
                if hr.is_ok() {
                    CoUninitialize();
                }
                if ret > 32 {
                    Ok(())
                } else {
                    Err(ret)
                }
            })
            .join()
            .unwrap_or(Err(0))
        }

        let ext = ext_lower(&path);
        let parent = path.parent().unwrap_or_else(|| Path::new("."));

        match ext.as_str() {
            "exe" | "lnk" => {
                // 1. 首选委托桌面 explorer.exe 启动（完全脱离本进程树/Job Object，便携版关闭清理不受影响）
                if let Err(desktop_err) = shell_execute_via_desktop_explorer(&path, parent) {
                    crate::logger::warn(
                        "桌面 Explorer 委托启动失败，回退 ShellExecuteW",
                        Some(&desktop_err),
                    );
                    // 2. 兜底直接调用 ShellExecuteW（支持提权弹 UAC）
                    shell_open_direct(&path, parent).map_err(|code| {
                        if code == 5 || code == 1223 {
                            anyhow!("已取消管理员授权，未启动 {}", label)
                        } else {
                            anyhow!("启动 {} 失败（ShellExecute 错误码 {}）", label, code)
                        }
                    })?;
                }
            }
            "bat" | "cmd" => {
                // 优先尝试脱离 Job Object 后台执行脚本，失败则回退普通无窗子进程
                let launched = Command::new("cmd.exe")
                    .args(["/C", &path_str])
                    .current_dir(parent)
                    .creation_flags(
                        CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB,
                    )
                    .spawn();
                if launched.is_err() {
                    Command::new("cmd.exe")
                        .args(["/C", &path_str])
                        .current_dir(parent)
                        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
                        .spawn()
                        .map_err(|e| anyhow!("执行启动脚本 {} 失败：{}", label, e))?;
                }
            }
            _ => return Err(anyhow!("不支持的启动文件类型")),
        }
    }

    #[cfg(not(windows))]
    {
        return Err(anyhow!("当前仅支持在 Windows 上启动 Photoshop"));
    }

    Ok(LaunchPsResult {
        status: "launched".to_string(),
        path: path_str,
        label,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_user_path_strips_quotes() {
        assert_eq!(
            clean_user_path(r#"  "C:\Program Files\Adobe\Adobe Photoshop 2025\Photoshop.exe"  "#),
            r"C:\Program Files\Adobe\Adobe Photoshop 2025\Photoshop.exe"
        );
    }

    #[test]
    fn test_derive_label_variants() {
        assert_eq!(
            derive_label(
                Path::new(r"C:\Program Files\Adobe\Adobe Photoshop 2025\Photoshop.exe"),
                false
            ),
            "Photoshop 2025"
        );
        assert_eq!(
            derive_label(
                Path::new(r"C:\Program Files\Adobe\Adobe Photoshop (Beta)\Photoshop.exe"),
                false
            ),
            "Photoshop (Beta)"
        );
        assert_eq!(
            derive_label(
                Path::new(r"D:\Portable\Adobe Photoshop 2026\PhotoshopPortable.exe"),
                true
            ),
            "Photoshop 2026（便携版）"
        );
        assert_eq!(
            derive_label(Path::new(r"D:\Scripts\启动PS.bat"), false),
            "启动PS（脚本）"
        );
        assert_eq!(
            derive_label(Path::new(r"C:\Users\me\Desktop\Photoshop 2025.lnk"), false),
            "Photoshop 2025（快捷方式）"
        );
    }

    #[test]
    fn test_prefer_outer_portable_launcher_deep_nested() {
        let base = std::env::temp_dir().join(format!("cb_ps_port_test_{}", std::process::id()));
        let inner_dir = base
            .join("App")
            .join("Program Files")
            .join("Adobe")
            .join("Adobe Photoshop 2026");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&inner_dir).unwrap();
        let outer = base.join("PhotoshopPortable.exe");
        let inner = inner_dir.join("Photoshop.exe");
        std::fs::write(&outer, b"").unwrap();
        std::fs::write(&inner, b"").unwrap();

        let resolved = prefer_outer_portable_launcher(inner);
        assert_eq!(normalize_key(&resolved), normalize_key(&outer));
        assert_eq!(derive_label(&resolved, true), "Photoshop 2026（便携版）");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn test_desktop_explorer_shell_dispatch_resolvable() {
        use windows::core::Interface;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IServiceProvider,
            CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::System::Variant::VARIANT;
        use windows::Win32::UI::Shell::{
            IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows,
            SID_STopLevelBrowser, ShellWindows, CSIDL_DESKTOP, SVGIO_BACKGROUND, SWC_DESKTOP,
            SWFO_NEEDDISPATCH,
        };
        let res = std::thread::spawn(|| unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let inner = (|| -> std::result::Result<(), String> {
                let sw: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)
                    .map_err(|e| format!("ShellWindows: {}", e))?;
                let loc = VARIANT::from(CSIDL_DESKTOP as i32);
                let empty = VARIANT::default();
                let mut hwnd = 0i32;
                let disp: IDispatch = sw
                    .FindWindowSW(&loc, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)
                    .map_err(|e| format!("FindWindowSW: {}", e))?;
                let sp: IServiceProvider = disp.cast().map_err(|e| format!("sp: {}", e))?;
                let browser: IShellBrowser = sp
                    .QueryService(&SID_STopLevelBrowser)
                    .map_err(|e| format!("browser: {}", e))?;
                let view = browser
                    .QueryActiveShellView()
                    .map_err(|e| format!("view: {}", e))?;
                let bg: IDispatch = view
                    .GetItemObject(SVGIO_BACKGROUND)
                    .map_err(|e| format!("bg: {}", e))?;
                let fv: IShellFolderViewDual = bg.cast().map_err(|e| format!("fv: {}", e))?;
                let app = fv.Application().map_err(|e| format!("app: {}", e))?;
                let _sd2: IShellDispatch2 = app.cast().map_err(|e| format!("sd2: {}", e))?;
                Ok(())
            })();
            if hr.is_ok() {
                CoUninitialize();
            }
            inner
        })
        .join()
        .unwrap();
        assert!(
            res.is_ok(),
            "desktop explorer IShellDispatch2 failed: {:?}",
            res
        );
    }
}
