use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const MANIFEST_JSON: &str = include_str!("../../uxp-bridge/manifest.json");
const INDEX_HTML: &str = include_str!("../../uxp-bridge/index.html");
const STYLE_CSS: &str = include_str!("../../uxp-bridge/style.css");
const BRIDGE_JS: &str = include_str!("../../uxp-bridge/bridge.js");
const ICON_PNG: &[u8] = include_bytes!("../../uxp-bridge/icon.png");
const ICON_PLUGIN_1X: &[u8] = include_bytes!("../../uxp-bridge/icons/plugin@1x.png");
const ICON_PLUGIN_2X: &[u8] = include_bytes!("../../uxp-bridge/icons/plugin@2x.png");
const ICON_PANEL_1X: &[u8] = include_bytes!("../../uxp-bridge/icons/panel@1x.png");
const ICON_PANEL_2X: &[u8] = include_bytes!("../../uxp-bridge/icons/panel@2x.png");

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestInfo {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    host: Option<ManifestHost>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestHost {
    #[serde(default)]
    min_version: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgePluginStatus {
    pub installed: bool,
    pub needs_update: bool,
    pub version: String,
    pub installed_version: String,
    pub installed_paths: Vec<String>,
    pub targets: Vec<String>,
    pub ps_running: bool,
}

fn manifest_info() -> Result<ManifestInfo> {
    serde_json::from_str(MANIFEST_JSON).context("内置桥接插件 manifest 解析失败")
}

fn standard_uxp_root() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Adobe").join("UXP"))
}

fn looks_like_uxp_root(path: &Path) -> bool {
    path.join("Plugins").is_dir() || path.join("PluginsInfo").is_dir()
}

/// 便携版 Photoshop 的用户数据目录通常位于启动器旁的 App\Roaming 或 Data\Roaming
fn portable_uxp_roots_from_exe(exe: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut cursor = exe.parent();
    for _ in 0..8 {
        let Some(dir) = cursor else {
            break;
        };
        let candidates = [
            dir.join("Roaming").join("Adobe").join("UXP"),
            dir.join("Data").join("Roaming").join("Adobe").join("UXP"),
            dir.join("App").join("Roaming").join("Adobe").join("UXP"),
        ];
        for cand in candidates {
            if looks_like_uxp_root(&cand) && !roots.iter().any(|r| r == &cand) {
                roots.push(cand);
            }
        }
        cursor = dir.parent();
    }
    roots
}

fn is_skipped_portable_scan_dir(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "users"
            | "$recycle.bin"
            | "system volume information"
            | "recovery"
            | "perflogs"
            | "msocache"
            | "boot"
            | "efi"
            | "config.msi"
            | "documents and settings"
    )
}

fn probe_portable_dir(dir: &Path, roots: &mut Vec<PathBuf>) {
    let portable_exe = dir.join("PhotoshopPortable.exe");
    if !portable_exe.is_file() {
        return;
    }
    for root in portable_uxp_roots_from_exe(&portable_exe) {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
}

fn is_local_scannable_drive(drive_root: &str) -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDriveTypeW;
        // 2 = DRIVE_REMOVABLE, 3 = DRIVE_FIXED；跳过网络映射盘(4)与光驱(5)避免卡顿
        let wide: Vec<u16> = drive_root
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let dtype = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        dtype == 2 || dtype == 3
    }
    #[cfg(not(windows))]
    {
        let _ = drive_root;
        true
    }
}

/// Photoshop 未运行时，在固定磁盘常见层级中查找便携版启动器，便于首次安装也能写入便携版目录
fn find_portable_uxp_roots_on_disks() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for letter in b'C'..=b'Z' {
        let drive_str = format!("{}:\\", letter as char);
        if !is_local_scannable_drive(&drive_str) {
            continue;
        }
        let drive_root = PathBuf::from(&drive_str);
        let Ok(entries) = fs::read_dir(&drive_root) else {
            continue;
        };
        let mut level1_dirs: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if is_skipped_portable_scan_dir(&name) {
                continue;
            }
            let dir = entry.path();
            probe_portable_dir(&dir, &mut roots);
            level1_dirs.push(dir);
        }
        for d1 in level1_dirs {
            let Ok(entries) = fs::read_dir(&d1) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if !ft.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if is_skipped_portable_scan_dir(&name) {
                    continue;
                }
                probe_portable_dir(&entry.path(), &mut roots);
            }
        }
    }
    roots
}

fn same_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn push_unique_root(roots: &mut Vec<PathBuf>, root: PathBuf) {
    if !roots.iter().any(|r| same_path(r, &root)) {
        roots.push(root);
    }
}

fn uxp_candidates_for_base(base: &Path) -> Vec<PathBuf> {
    vec![
        base.to_path_buf(),
        base.join("UXP"),
        base.join("Adobe").join("UXP"),
        base.join("Roaming").join("Adobe").join("UXP"),
        base.join("Data").join("Roaming").join("Adobe").join("UXP"),
        base.join("App").join("Roaming").join("Adobe").join("UXP"),
    ]
}

fn find_uxp_recursive(dir: &Path, depth: usize, visited: &mut usize, out: &mut Option<PathBuf>) {
    if depth == 0 || *visited > 2000 || out.is_some() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if *visited > 2000 || out.is_some() {
            break;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if is_skipped_portable_scan_dir(&name) {
            continue;
        }
        *visited += 1;
        let path = entry.path();
        if name.eq_ignore_ascii_case("uxp") && looks_like_uxp_root(&path) {
            *out = Some(path);
            return;
        }
        find_uxp_recursive(&path, depth - 1, visited, out);
    }
}

/// 解析用户手动选择的目录：支持选择 Photoshop 根目录、便携版 App/Roaming 目录，或直接选择 Adobe\UXP 目录
pub fn resolve_manual_uxp_dir(input: &str) -> Result<PathBuf> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(anyhow!("请选择一个目录"));
    }
    let path = PathBuf::from(raw);
    if !path.exists() {
        return Err(anyhow!("目录不存在: {}", path.display()));
    }
    let base = if path.is_file() {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.clone())
    } else {
        path.clone()
    };
    if base.parent().is_none() {
        return Err(anyhow!(
            "请不要直接选择磁盘根目录，请选择 Photoshop 根目录或 Adobe\\UXP 目录"
        ));
    }
    if looks_like_uxp_root(&base)
        || base
            .file_name()
            .map(|n| n.to_string_lossy().eq_ignore_ascii_case("uxp"))
            .unwrap_or(false)
    {
        return Ok(base);
    }
    for cand in uxp_candidates_for_base(&base) {
        if cand.is_dir()
            && (looks_like_uxp_root(&cand)
                || cand
                    .file_name()
                    .map(|n| n.to_string_lossy().eq_ignore_ascii_case("uxp"))
                    .unwrap_or(false))
        {
            return Ok(cand);
        }
    }
    if let Some(root) = portable_uxp_roots_from_exe(&base.join("Photoshop.exe"))
        .into_iter()
        .next()
    {
        return Ok(root);
    }
    let mut visited = 0usize;
    let mut found: Option<PathBuf> = None;
    find_uxp_recursive(&base, 5, &mut visited, &mut found);
    if let Some(root) = found {
        return Ok(root);
    }
    Err(anyhow!(
        "未在所选目录下找到 Photoshop 的 UXP 用户数据目录（应包含 Plugins 或 PluginsInfo）。请选择 Photoshop 根目录，或 ...\\Roaming\\Adobe\\UXP / ...\\Data\\Roaming\\Adobe\\UXP 目录"
    ))
}

pub fn target_uxp_roots(manual: Option<&str>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(m) = manual.map(str::trim).filter(|s| !s.is_empty()) {
        let root = resolve_manual_uxp_dir(m).unwrap_or_else(|_| PathBuf::from(m));
        push_unique_root(&mut roots, root);
    }
    if let Some(std) = standard_uxp_root() {
        push_unique_root(&mut roots, std);
    }
    #[cfg(windows)]
    if let Some(exe) = crate::win32_dock::photoshop_exe_path() {
        for root in portable_uxp_roots_from_exe(Path::new(&exe)) {
            push_unique_root(&mut roots, root);
        }
    }
    for root in find_portable_uxp_roots_on_disks() {
        push_unique_root(&mut roots, root);
    }
    roots
}

fn plugin_folder_name(info: &ManifestInfo) -> String {
    format!("{}_{}", info.id, info.version)
}

fn write_plugin_files(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("创建插件目录失败: {:?}", dir))?;
    let icons_dir = dir.join("icons");
    fs::create_dir_all(&icons_dir)
        .with_context(|| format!("创建插件图标目录失败: {:?}", icons_dir))?;
    let files: [(&str, &[u8]); 11] = [
        ("manifest.json", MANIFEST_JSON.as_bytes()),
        ("index.html", INDEX_HTML.as_bytes()),
        ("style.css", STYLE_CSS.as_bytes()),
        ("bridge.js", BRIDGE_JS.as_bytes()),
        ("icon.png", ICON_PNG),
        ("icons/plugin.png", ICON_PLUGIN_1X),
        ("icons/plugin@1x.png", ICON_PLUGIN_1X),
        ("icons/plugin@2x.png", ICON_PLUGIN_2X),
        ("icons/panel.png", ICON_PANEL_1X),
        ("icons/panel@1x.png", ICON_PANEL_1X),
        ("icons/panel@2x.png", ICON_PANEL_2X),
    ];
    for (name, bytes) in files {
        fs::write(dir.join(name), bytes).with_context(|| format!("写入插件文件失败: {}", name))?;
    }
    Ok(())
}

fn cleanup_old_versions(external_dir: &Path, info: &ManifestInfo, keep_folder: &str) {
    let prefix = format!("{}_", info.id);
    if let Ok(entries) = fs::read_dir(external_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name != keep_folder && name.starts_with(&prefix) && path.is_dir() {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}

fn load_ps_json(path: &Path) -> Result<Value> {
    if !path.exists() {
        return Ok(json!({ "plugins": [] }));
    }
    let raw = fs::read_to_string(path).with_context(|| format!("读取 {:?} 失败", path))?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(json!({ "plugins": [] }));
    }
    serde_json::from_str::<Value>(trimmed).with_context(|| format!("解析 {:?} 失败", path))
}

fn upsert_ps_plugin_entry(doc: &mut Value, info: &ManifestInfo, folder: &str) {
    if !doc.is_object() {
        *doc = json!({ "plugins": [] });
    }
    let obj = doc.as_object_mut().unwrap();
    let plugins_val = obj
        .entry("plugins".to_string())
        .or_insert_with(|| json!([]));
    if !plugins_val.is_array() {
        *plugins_val = json!([]);
    }
    let arr = plugins_val.as_array_mut().unwrap();
    arr.retain(|item| item.get("pluginId").and_then(|v| v.as_str()) != Some(info.id.as_str()));
    let host_min = info
        .host
        .as_ref()
        .map(|h| h.min_version.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("26.0.0")
        .to_string();
    arr.push(json!({
        "hostMinVersion": host_min,
        "name": info.name,
        "path": format!("$localPlugins\\External\\{}", folder),
        "pluginId": info.id,
        "status": "enabled",
        "type": "uxp",
        "versionString": info.version,
    }));
}

fn save_ps_json(path: &Path, doc: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // 改写 Adobe PS.json 前保留一份备份，降低意外损坏风险
    if path.is_file() {
        let bak = path.with_extension("json.bak");
        let _ = fs::copy(path, &bak);
    }
    let mut text = serde_json::to_string_pretty(doc)?;
    text.push('\n');
    // 必须 UTF-8 无 BOM，Adobe 的解析器遇到 BOM 会读取失败；使用原子写避免半截文件
    crate::storage::atomic_write(path, text.as_bytes())
        .with_context(|| format!("写入 {:?} 失败", path))?;
    Ok(())
}

fn installed_for_root(root: &Path, info: &ManifestInfo) -> Option<(String, String, bool)> {
    let ps_json_path = root.join("PluginsInfo").join("v1").join("PS.json");
    let doc = load_ps_json(&ps_json_path).ok()?;
    let arr = doc.get("plugins").and_then(|v| v.as_array())?;
    let entry = arr
        .iter()
        .find(|item| item.get("pluginId").and_then(|v| v.as_str()) == Some(info.id.as_str()))?;
    let status = entry
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("enabled");
    if status != "enabled" {
        return None;
    }
    let version = entry
        .get("versionString")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let rel_path = entry.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let folder = rel_path.rsplit(['\\', '/']).next().unwrap_or("");
    if folder.is_empty() {
        return None;
    }
    let dir = root.join("Plugins").join("External").join(folder);
    if !dir.join("manifest.json").is_file() {
        return None;
    }
    let script_outdated = fs::read(dir.join("bridge.js"))
        .map(|bytes| bytes != BRIDGE_JS.as_bytes())
        .unwrap_or(true);
    Some((version, dir.to_string_lossy().to_string(), script_outdated))
}

fn status_for_roots(info: &ManifestInfo, roots: &[PathBuf]) -> BridgePluginStatus {
    let mut installed_paths: Vec<String> = Vec::new();
    let mut installed_version = String::new();
    let mut needs_update = false;
    for root in roots {
        if let Some((ver, path, script_outdated)) = installed_for_root(root, info) {
            if installed_version.is_empty() {
                installed_version = ver.clone();
            }
            if ver != info.version || script_outdated {
                needs_update = true;
            }
            installed_paths.push(path);
        }
    }
    let installed = !installed_paths.is_empty();
    #[cfg(windows)]
    let ps_running = crate::win32_dock::find_photoshop_window().is_some();
    #[cfg(not(windows))]
    let ps_running = false;
    BridgePluginStatus {
        installed,
        needs_update,
        version: info.version.clone(),
        installed_version,
        installed_paths,
        targets: roots
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
        ps_running,
    }
}

pub fn bridge_plugin_status(manual: Option<&str>) -> Result<BridgePluginStatus> {
    let info = manifest_info()?;
    Ok(status_for_roots(&info, &target_uxp_roots(manual)))
}

fn install_into_roots(info: &ManifestInfo, roots: &[PathBuf]) -> Result<()> {
    let folder = plugin_folder_name(info);
    if roots.is_empty() {
        return Err(anyhow!("无法确定 Photoshop 的用户插件目录"));
    }
    for root in roots {
        let external_dir = root.join("Plugins").join("External");
        fs::create_dir_all(&external_dir)
            .with_context(|| format!("创建插件目录失败: {:?}", external_dir))?;
        cleanup_old_versions(&external_dir, info, &folder);
        write_plugin_files(&external_dir.join(&folder))?;
        let ps_json_path = root.join("PluginsInfo").join("v1").join("PS.json");
        let mut doc = load_ps_json(&ps_json_path)?;
        upsert_ps_plugin_entry(&mut doc, info, &folder);
        save_ps_json(&ps_json_path, &doc)?;
    }
    Ok(())
}

pub fn install_bridge_plugin(manual: Option<&str>) -> Result<BridgePluginStatus> {
    let info = manifest_info()?;
    let roots = target_uxp_roots(manual);
    install_into_roots(&info, &roots)?;
    Ok(status_for_roots(&info, &roots))
}

/// 若用户已安装插件但 bridge.js 脚本落后于内置最新版且 PS 未运行，静默同步脚本文件以便下次启动 PS 直接生效
pub fn sync_installed_plugin_if_idle(manual: Option<&str>) -> bool {
    let Ok(info) = manifest_info() else {
        return false;
    };
    let roots = target_uxp_roots(manual);
    let status = status_for_roots(&info, &roots);
    if status.installed && status.needs_update && !status.ps_running {
        return install_into_roots(&info, &roots).is_ok();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_info() -> ManifestInfo {
        manifest_info().expect("manifest should parse")
    }

    #[test]
    fn test_manifest_embedded() {
        let info = sample_info();
        assert_eq!(info.id, "dev.canvasbridge.ps");
        assert!(!info.version.is_empty());
        assert!(!ICON_PNG.is_empty());
    }

    #[test]
    fn test_upsert_preserves_other_plugins() {
        let info = sample_info();
        let mut doc = json!({
            "plugins": [
                { "pluginId": "other.plugin", "name": "Other", "status": "enabled" },
                { "pluginId": info.id, "name": "Old", "versionString": "0.0.1", "status": "disabled" }
            ]
        });
        let folder = plugin_folder_name(&info);
        upsert_ps_plugin_entry(&mut doc, &info, &folder);
        let arr = doc.get("plugins").and_then(|v| v.as_array()).unwrap();
        assert_eq!(arr.len(), 2);
        let other = arr
            .iter()
            .find(|x| x["pluginId"] == "other.plugin")
            .unwrap();
        assert_eq!(other["name"], "Other");
        let ours: Vec<_> = arr
            .iter()
            .filter(|x| x["pluginId"] == info.id.as_str())
            .collect();
        assert_eq!(ours.len(), 1);
        assert_eq!(ours[0]["versionString"], info.version);
        assert_eq!(ours[0]["status"], "enabled");
        assert!(ours[0]["path"]
            .as_str()
            .unwrap()
            .ends_with(&format!("External\\{}", folder)));
    }

    #[test]
    fn test_install_into_temp_user_root() {
        let info = sample_info();
        let root = std::env::temp_dir().join(format!("cb_plugin_test_{}", uuid::Uuid::new_v4()));
        let ps_json = root.join("PluginsInfo").join("v1").join("PS.json");
        fs::create_dir_all(ps_json.parent().unwrap()).unwrap();
        fs::write(
            &ps_json,
            r#"{"plugins":[{"pluginId":"other.plugin","name":"Other","status":"enabled"}]}"#,
        )
        .unwrap();

        let status_before = status_for_roots(&info, std::slice::from_ref(&root));
        assert!(!status_before.installed);

        install_into_roots(&info, std::slice::from_ref(&root)).unwrap();
        let folder = plugin_folder_name(&info);
        let plugin_dir = root.join("Plugins").join("External").join(&folder);
        for f in [
            "manifest.json",
            "index.html",
            "style.css",
            "bridge.js",
            "icon.png",
            "icons/plugin@1x.png",
            "icons/plugin@2x.png",
            "icons/panel@1x.png",
            "icons/panel@2x.png",
        ] {
            assert!(plugin_dir.join(f).is_file(), "missing {}", f);
        }

        let status_after = status_for_roots(&info, std::slice::from_ref(&root));
        assert!(status_after.installed);
        assert!(!status_after.needs_update);
        assert_eq!(status_after.installed_version, info.version);

        let saved = fs::read_to_string(&ps_json).unwrap();
        assert!(!saved.starts_with('\u{feff}'));
        let doc: Value = serde_json::from_str(&saved).unwrap();
        let arr = doc.get("plugins").and_then(|v| v.as_array()).unwrap();
        assert!(arr.iter().any(|x| x["pluginId"] == "other.plugin"));
        assert!(arr.iter().any(|x| x["pluginId"] == info.id.as_str()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_portable_root_from_launcher_path() {
        let base = std::env::temp_dir().join(format!("cb_portable_test_{}", uuid::Uuid::new_v4()));
        let uxp = base.join("App").join("Roaming").join("Adobe").join("UXP");
        fs::create_dir_all(uxp.join("Plugins").join("External")).unwrap();
        let exe = base.join("PhotoshopPortable.exe");
        fs::write(&exe, b"stub").unwrap();
        let roots = portable_uxp_roots_from_exe(&exe);
        assert!(roots.iter().any(|r| r == &uxp));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_resolve_manual_uxp_dir() {
        let base = std::env::temp_dir().join(format!("cb_manual_test_{}", uuid::Uuid::new_v4()));
        let uxp = base.join("App").join("Roaming").join("Adobe").join("UXP");
        fs::create_dir_all(uxp.join("Plugins").join("External")).unwrap();
        let from_root = resolve_manual_uxp_dir(base.to_str().unwrap()).unwrap();
        assert_eq!(from_root, uxp);
        let from_uxp = resolve_manual_uxp_dir(uxp.to_str().unwrap()).unwrap();
        assert_eq!(from_uxp, uxp);
        let _ = fs::remove_dir_all(&base);
    }
}
