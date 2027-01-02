use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::ImageEncoder;

use crate::models::{
    builtin_domestic_profiles, default_backup_dir, default_website_url_for_preset,
    is_legacy_unconfigured_seed, ApiConfigExport, ApiConfigImportResult, AppSettings,
    BackupCleanupResult, CapturedImage, ComfyWorkflowItem, GenerationTask, PromptHistoryItem,
    PromptPreset, ProviderProfile, BUILTIN_SEED_VERSION,
};

const HISTORY_LIMIT: usize = 80;
const PROMPT_HISTORY_LIMIT: usize = 50;
const DATA_POINTER_NAME: &str = "canvas-bridge-ps.data-dir";
const DPAPI_PREFIX: &str = "dpapi:";
const DATA_FILES: [&str; 6] = [
    "settings.json",
    "history.json",
    "presets.json",
    "prompt_history.json",
    "image_index.json",
    "comfy_workflows.json",
];

/// 原子写文件：先写同目录临时文件，再 rename 替换，避免崩溃/断电导致 JSON 损坏
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let tmp_name = format!(
        ".{}.tmp.{}.{}",
        file_name,
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, bytes).with_context(|| format!("写入临时文件 {:?} 失败", tmp_path))?;
    if fs::rename(&tmp_path, path).is_err() {
        // Windows 上目标文件已存在时 rename 可能失败，先覆盖写入再清临时文件
        let res = fs::write(path, bytes).with_context(|| format!("写入 {:?} 失败", path));
        let _ = fs::remove_file(&tmp_path);
        return res;
    }
    Ok(())
}

#[cfg(windows)]
mod secret {
    use anyhow::{anyhow, Result};
    use base64::Engine;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    use super::DPAPI_PREFIX;

    pub fn encrypt_api_key(plain: &str) -> Result<String> {
        let trimmed = plain.trim();
        if trimmed.is_empty() || trimmed.starts_with(DPAPI_PREFIX) {
            return Ok(trimmed.to_string());
        }
        let mut input = trimmed.as_bytes().to_vec();
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: input.len() as u32,
            pbData: input.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptProtectData(
                &in_blob,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
            .map_err(|e| anyhow!("DPAPI 加密失败: {}", e))?;
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let encoded = base64::engine::general_purpose::STANDARD.encode(slice);
            let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
            Ok(format!("{}{}", DPAPI_PREFIX, encoded))
        }
    }

    pub fn decrypt_api_key(stored: &str) -> Result<String> {
        let trimmed = stored.trim();
        let Some(b64) = trimmed.strip_prefix(DPAPI_PREFIX) else {
            return Ok(trimmed.to_string());
        };
        let mut cipher = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| anyhow!("DPAPI 密文 Base64 解码失败: {}", e))?;
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: cipher.len() as u32,
            pbData: cipher.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &in_blob,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
            .map_err(|e| anyhow!("DPAPI 解密失败（可能来自其他电脑或 Windows 账户）: {}", e))?;
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let plain = String::from_utf8(slice.to_vec())
                .map_err(|e| anyhow!("DPAPI 明文 UTF-8 解码失败: {}", e))?;
            let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
            Ok(plain)
        }
    }
}

#[cfg(not(windows))]
mod secret {
    use anyhow::Result;

    pub fn encrypt_api_key(plain: &str) -> Result<String> {
        Ok(plain.trim().to_string())
    }

    pub fn decrypt_api_key(stored: &str) -> Result<String> {
        Ok(stored.trim().to_string())
    }
}

fn encrypt_settings_for_disk(settings: &AppSettings) -> AppSettings {
    let mut disk = settings.clone();
    for p in &mut disk.profiles {
        if !p.api_key.trim().is_empty() {
            if let Ok(enc) = secret::encrypt_api_key(&p.api_key) {
                p.api_key = enc;
            }
        }
    }
    disk
}

/// 解密磁盘读取到的设置；返回 `(是否发现需自动升级的明文 Key)`
fn decrypt_settings_from_disk(settings: &mut AppSettings) -> bool {
    let mut had_plaintext_key = false;
    for p in &mut settings.profiles {
        let raw = p.api_key.trim().to_string();
        if raw.is_empty() {
            continue;
        }
        if raw.starts_with(DPAPI_PREFIX) {
            match secret::decrypt_api_key(&raw) {
                Ok(plain) => p.api_key = plain,
                Err(_) => {
                    // 跨电脑直接拷贝了加密 settings.json 时清空无法解密的密文，提示使用「导入 API 配置」
                    p.api_key = String::new();
                }
            }
        } else {
            had_plaintext_key = true;
        }
    }
    had_plaintext_key
}

fn sanitize_component(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() {
        "未命名".to_string()
    } else if trimmed.chars().count() > 60 {
        trimmed.chars().take(60).collect()
    } else {
        trimmed.to_string()
    }
}

/// 把文档标题转成文件夹名：去扩展名、替换非法字符
fn sanitize_source_name(name: &str) -> String {
    let n = name.trim();
    if n.is_empty() {
        return "文生图".to_string();
    }
    let stem = std::path::Path::new(n)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(n);
    let cleaned = sanitize_component(stem);
    if cleaned.is_empty() || cleaned == "未命名" {
        "文生图".to_string()
    } else {
        cleaned
    }
}

fn task_date_folder(created_at: &str) -> String {
    DateTime::parse_from_rfc3339(created_at)
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| Local::now().format("%Y-%m-%d").to_string())
}

fn sanitize_image_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn paths_equal(a: &Path, b: &Path) -> bool {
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

/// 将 src 移到 dst；目标已存在时保留目标并删除源；跨盘时自动回退为复制+删除
fn move_file_into_place(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if dst.is_file() {
        if !paths_equal(src, dst) {
            let _ = fs::remove_file(src);
        }
        return Ok(());
    }
    if paths_equal(src, dst) {
        return Ok(());
    }
    if fs::rename(src, dst).is_err() {
        fs::copy(src, dst).with_context(|| format!("复制图片到 {:?} 失败", dst))?;
        if !dst.is_file() {
            return Err(anyhow!("复制图片后目标文件不存在: {:?}", dst));
        }
        let _ = fs::remove_file(src);
    }
    Ok(())
}

fn find_file_in_tree(
    dir: &Path,
    filename: &str,
    depth: usize,
    visited: &mut usize,
) -> Option<PathBuf> {
    if depth == 0 || *visited > 5000 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        if *visited > 5000 {
            break;
        }
        *visited += 1;
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file() {
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(filename)
            {
                return Some(path);
            }
        } else if ft.is_dir() {
            if let Some(found) = find_file_in_tree(&path, filename, depth - 1, visited) {
                return Some(found);
            }
        }
    }
    None
}

fn is_cargo_build_dir(dir: &Path) -> bool {
    let norm = dir
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    norm.ends_with("\\target\\debug")
        || norm.ends_with("\\target\\release")
        || norm.contains("\\target\\debug\\")
        || norm.contains("\\target\\release\\")
}

/// 软件默认根目录：优先跟随程序安装目录（便携落盘）；开发调试或安装目录只读时默认落到 D:\Canvas Bridge PS
pub fn default_app_base_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if !is_cargo_build_dir(dir) && ensure_dir_writable(dir) {
                return dir.to_path_buf();
            }
        }
    }
    #[cfg(windows)]
    {
        if Path::new("D:\\").is_dir() {
            // 不在此处提前建目录，避免已指向其他安装目录时误生成空文件夹；实际落盘由 resolve_initial_data_root 校验可写性
            return PathBuf::from(r"D:\Canvas Bridge PS");
        }
    }
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Canvas Bridge PS")
}

/// 默认软件数据目录：<安装目录>\AppData（默认 D:\Canvas Bridge PS\AppData）
fn default_data_root() -> PathBuf {
    default_app_base_dir().join("AppData")
}

/// 默认图片保存目录（缓存与备份）：<安装目录>\Images（默认 D:\Canvas Bridge PS\Images）
pub fn default_images_root() -> PathBuf {
    default_app_base_dir().join("Images")
}

fn legacy_appdata_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(roam) = dirs::config_dir() {
        out.push(roam.join("CanvasBridgePS"));
    }
    if let Some(local) = dirs::data_local_dir() {
        let p = local.join("CanvasBridgePS");
        if !out.iter().any(|x| paths_equal(x, &p)) {
            out.push(p);
        }
    }
    out
}

fn legacy_pictures_root() -> Option<PathBuf> {
    dirs::picture_dir().map(|p| p.join("CanvasBridgePS"))
}

fn copy_dir_tree_missing(src: &Path, dst: &Path) {
    let Ok(entries) = fs::read_dir(src) else {
        return;
    };
    let _ = fs::create_dir_all(dst);
    for entry in entries.flatten() {
        let path = entry.path();
        let target = dst.join(entry.file_name());
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            copy_dir_tree_missing(&path, &target);
        } else if ft.is_file() && !target.exists() {
            let _ = fs::copy(&path, &target);
        }
    }
}

fn move_dir_tree_into_place(src: &Path, dst: &Path) -> usize {
    let Ok(entries) = fs::read_dir(src) else {
        return 0;
    };
    let _ = fs::create_dir_all(dst);
    let mut moved = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let target = dst.join(entry.file_name());
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            moved += move_dir_tree_into_place(&path, &target);
            let _ = fs::remove_dir(&path);
        } else if ft.is_file() && move_file_into_place(&path, &target).is_ok() {
            moved += 1;
        }
    }
    let _ = fs::remove_dir(src);
    moved
}

fn rewrite_path_prefix(path: &Path, old_prefix: &Path, new_prefix: &Path) -> Option<PathBuf> {
    let p_str = path.to_string_lossy();
    let old_str = old_prefix
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();
    #[cfg(windows)]
    let matched = p_str.len() >= old_str.len()
        && p_str[..old_str.len()].eq_ignore_ascii_case(&old_str)
        && (p_str.len() == old_str.len()
            || matches!(p_str.as_bytes()[old_str.len()], b'\\' | b'/'));
    #[cfg(not(windows))]
    let matched = p_str.starts_with(&old_str)
        && (p_str.len() == old_str.len()
            || matches!(p_str.as_bytes()[old_str.len()], b'\\' | b'/'));
    if !matched {
        return None;
    }
    let rest = p_str[old_str.len()..].trim_start_matches(['\\', '/']);
    if rest.is_empty() {
        Some(new_prefix.to_path_buf())
    } else {
        Some(new_prefix.join(rest))
    }
}

fn ensure_dir_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".cb_write_test_{}", std::process::id()));
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn pointer_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join(DATA_POINTER_NAME));
        }
    }
    if let Some(local) = dirs::data_local_dir() {
        paths.push(local.join("CanvasBridgePS").join("data-dir.txt"));
    }
    if let Some(roam) = dirs::config_dir() {
        paths.push(roam.join("CanvasBridgePS").join("data-dir.txt"));
    }
    paths
}

fn read_data_pointer() -> Option<PathBuf> {
    for path in pointer_candidates() {
        if let Ok(raw) = fs::read_to_string(&path) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let dir = PathBuf::from(trimmed);
                if ensure_dir_writable(&dir) {
                    return Some(dir);
                }
            }
        }
    }
    None
}

fn write_data_pointer(dir: &Path) -> bool {
    let value = dir.to_string_lossy().to_string();
    let mut any_ok = false;
    for path in pointer_candidates() {
        if let Some(parent) = path.parent() {
            if fs::create_dir_all(parent).is_err() {
                continue;
            }
        }
        if fs::write(&path, &value).is_ok() {
            any_ok = true;
        }
    }
    any_ok
}

fn clear_data_pointers() {
    for path in pointer_candidates() {
        if path.is_file() {
            let _ = fs::remove_file(&path);
        }
    }
}

fn resolve_initial_data_root() -> PathBuf {
    if let Ok(env_dir) = std::env::var("CANVAS_BRIDGE_PS_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            let dir = PathBuf::from(trimmed);
            if ensure_dir_writable(&dir) {
                return dir;
            }
        }
    }
    if let Some(pointer) = read_data_pointer() {
        return pointer;
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    candidates.push(default_data_root());
    #[cfg(windows)]
    if Path::new("D:\\").is_dir() {
        candidates.push(PathBuf::from(r"D:\Canvas Bridge PS\AppData"));
    }
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("Canvas Bridge PS").join("AppData"));
    }
    if let Some(roam) = dirs::config_dir() {
        candidates.push(roam.join("CanvasBridgePS"));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("CanvasBridgePS").join("AppData"));
    }
    candidates.push(std::env::temp_dir().join("CanvasBridgePS-AppData"));
    for cand in &candidates {
        if ensure_dir_writable(cand) {
            return cand.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("AppData"))
}

fn copy_missing_metadata(from: &Path, to: &Path) {
    for name in DATA_FILES {
        let src = from.join(name);
        let dst = to.join(name);
        if src.is_file() && !dst.exists() {
            let _ = fs::copy(&src, &dst);
        }
    }
    let old_logs = from.join("logs");
    if old_logs.is_dir() {
        copy_dir_tree_missing(&old_logs, &to.join("logs"));
    }
}

#[derive(Clone)]
pub struct AppStorage {
    root: Arc<RwLock<PathBuf>>,
    /// 旧版本遗留的 C 盘缓存目录，仅作迁移来源与写入失败时的兜底
    images_dir: PathBuf,
    /// 当前备份根目录，同时也是图片缓存的实际存放位置
    backup_root: Arc<RwLock<Option<PathBuf>>>,
    /// 图片 ID -> 实际文件路径（文件本体在备份目录中）
    image_index: Arc<RwLock<HashMap<String, PathBuf>>>,
}

impl AppStorage {
    pub fn new() -> Result<Self> {
        let base = resolve_initial_data_root();
        fs::create_dir_all(&base)
            .with_context(|| format!("Failed to create storage directory {:?}", base))?;
        // 首次从旧版 C 盘 AppData 迁移到 <安装目录>\AppData（默认 D:\Canvas Bridge PS\AppData）
        if !base.join("settings.json").exists() {
            for old_root in legacy_appdata_roots() {
                if !paths_equal(&base, &old_root) && old_root.join("settings.json").is_file() {
                    copy_missing_metadata(&old_root, &base);
                    break;
                }
            }
        }
        Ok(Self::from_root(base))
    }

    pub(crate) fn from_root(root: PathBuf) -> Self {
        let images_dir = root.join("images");
        let image_index = Self::load_index_map(&root);
        Self {
            root: Arc::new(RwLock::new(root)),
            images_dir,
            backup_root: Arc::new(RwLock::new(None)),
            image_index: Arc::new(RwLock::new(image_index)),
        }
    }

    fn root_dir(&self) -> PathBuf {
        self.root.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn data_root(&self) -> PathBuf {
        self.root_dir()
    }

    pub fn default_data_root() -> PathBuf {
        default_data_root()
    }

    /// 切换软件数据目录：把设置/历史等小文件复制到新目录，并记录指针供下次启动使用
    pub fn switch_data_root(&self, dir: &str) -> Result<PathBuf> {
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("请选择数据目录"));
        }
        let new_root = PathBuf::from(trimmed);
        if !ensure_dir_writable(&new_root) {
            return Err(anyhow!("该目录不可写，请选择其他目录"));
        }
        let old_root = self.root_dir();
        if !paths_equal(&old_root, &new_root) {
            for name in DATA_FILES {
                let src = old_root.join(name);
                if src.is_file() {
                    let dst = new_root.join(name);
                    fs::copy(&src, &dst)
                        .with_context(|| format!("复制 {:?} 到新数据目录失败", src))?;
                }
            }
        }
        if paths_equal(&new_root, &default_data_root()) {
            clear_data_pointers();
        } else if !write_data_pointer(&new_root) {
            return Err(anyhow!(
                "无法记录新的数据目录位置，请检查程序目录或用户目录写权限"
            ));
        }
        *self.root.write().unwrap_or_else(|e| e.into_inner()) = new_root.clone();
        Ok(new_root)
    }

    /// 将旧版默认 C 盘图片目录（Pictures\CanvasBridgePS）自动迁移到当前默认图片目录（<安装目录>\Images）
    pub fn migrate_legacy_backup_dir(&self, settings: &mut AppSettings) -> usize {
        let Some(old_pic_dir) = legacy_pictures_root() else {
            return 0;
        };
        let target_dir = default_images_root();
        if paths_equal(&old_pic_dir, &target_dir) {
            return 0;
        }
        let current = settings.backup_dir.trim();
        let points_to_legacy = current.is_empty() || paths_equal(Path::new(current), &old_pic_dir);
        if !points_to_legacy {
            return 0;
        }
        let moved = self.migrate_backup_dir_from_to(&old_pic_dir, &target_dir);
        settings.backup_dir = target_dir.to_string_lossy().to_string();
        let _ = self.save_settings(settings);
        moved
    }

    fn migrate_backup_dir_from_to(&self, old_dir: &Path, new_dir: &Path) -> usize {
        let moved = if old_dir.is_dir() && !paths_equal(old_dir, new_dir) {
            move_dir_tree_into_place(old_dir, new_dir)
        } else {
            0
        };
        let mut changed = false;
        {
            let mut map = self.image_index.write().unwrap_or_else(|e| e.into_inner());
            for path in map.values_mut() {
                if let Some(rewritten) = rewrite_path_prefix(path, old_dir, new_dir) {
                    *path = rewritten;
                    changed = true;
                }
            }
        }
        if changed {
            self.save_index();
        }
        moved
    }

    fn index_path(&self) -> PathBuf {
        self.root_dir().join("image_index.json")
    }

    fn load_index_map(root: &Path) -> HashMap<String, PathBuf> {
        if let Ok(raw) = fs::read_to_string(root.join("image_index.json")) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) {
                return map
                    .into_iter()
                    .map(|(k, v)| (k, PathBuf::from(v)))
                    .collect();
            }
        }
        HashMap::new()
    }

    fn save_index(&self) {
        let map: HashMap<String, String> = {
            let guard = self.image_index.read().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .map(|(k, v)| (k.clone(), v.to_string_lossy().to_string()))
                .collect()
        };
        let _ = atomic_write(
            &self.index_path(),
            serde_json::to_string_pretty(&map)
                .unwrap_or_default()
                .as_bytes(),
        );
    }

    pub fn set_backup_dir(&self, dir: &str) {
        let trimmed = dir.trim();
        let base = if trimmed.is_empty() {
            default_backup_dir()
        } else {
            trimmed.to_string()
        };
        *self.backup_root.write().unwrap_or_else(|e| e.into_inner()) = Some(PathBuf::from(base));
    }

    fn backup_base(&self) -> Option<PathBuf> {
        self.backup_root
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        self.backup_base().map(|b| b.join(".cache"))
    }

    fn register_path(&self, id: &str, path: &Path) {
        {
            self.image_index
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id.to_string(), path.to_path_buf());
        }
        self.save_index();
    }

    fn lookup_path(&self, id: &str) -> Option<PathBuf> {
        self.image_index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    fn forget_path(&self, id: &str) {
        let removed = self
            .image_index
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
            .is_some();
        if removed {
            self.save_index();
        }
    }

    fn forget_index_for_file(&self, path: &Path) {
        let changed = {
            let mut map = self.image_index.write().unwrap_or_else(|e| e.into_inner());
            let before = map.len();
            map.retain(|_, p| !paths_equal(p, path));
            map.len() != before
        };
        if changed {
            self.save_index();
        }
    }

    fn is_cache_or_legacy_path(&self, path: &Path) -> bool {
        if path.starts_with(&self.images_dir) {
            return true;
        }
        if let Some(cache) = self.cache_dir() {
            if path.starts_with(&cache) {
                return true;
            }
        }
        false
    }

    fn settings_path(&self) -> PathBuf {
        self.root_dir().join("settings.json")
    }

    fn presets_path(&self) -> PathBuf {
        self.root_dir().join("presets.json")
    }

    fn history_path(&self) -> PathBuf {
        self.root_dir().join("history.json")
    }

    fn prompt_history_path(&self) -> PathBuf {
        self.root_dir().join("prompt_history.json")
    }

    fn comfy_workflows_path(&self) -> PathBuf {
        self.root_dir().join("comfy_workflows.json")
    }

    pub fn load_comfy_workflows(&self) -> Vec<ComfyWorkflowItem> {
        let path = self.comfy_workflows_path();
        if !path.exists() {
            let seeded = crate::providers::comfyui::builtin_comfy_workflows();
            let _ = self.save_comfy_workflows(&seeded);
            return seeded;
        }
        let Some(mut workflows) = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<ComfyWorkflowItem>>(&raw).ok())
        else {
            return Vec::new();
        };
        let mut migrated = false;
        for workflow in &mut workflows {
            migrated |= crate::providers::comfyui::backfill_comfy_workflow_mapping(workflow);
        }
        if migrated {
            let _ = self.save_comfy_workflows(&workflows);
        }
        workflows
    }

    pub fn save_comfy_workflows(&self, list: &[ComfyWorkflowItem]) -> Result<()> {
        let json = serde_json::to_string_pretty(list)?;
        atomic_write(&self.comfy_workflows_path(), json.as_bytes())?;
        Ok(())
    }

    pub fn upsert_comfy_workflow(
        &self,
        mut item: ComfyWorkflowItem,
    ) -> Result<Vec<ComfyWorkflowItem>> {
        let mut list = self.load_comfy_workflows();
        item.updated_at = Utc::now().to_rfc3339();
        if item.id.trim().is_empty() {
            item.id = format!("wf_{}", uuid::Uuid::new_v4().simple());
        }
        item.name = item.name.trim().to_string();
        let name_key = item.name.to_lowercase();
        if list
            .iter()
            .any(|w| w.id != item.id && w.name.trim().to_lowercase() == name_key)
        {
            return Err(anyhow!("已存在同名工作流「{}」，请换一个名称", item.name));
        }
        if let Some(existing) = list.iter_mut().find(|w| w.id == item.id) {
            *existing = item;
        } else {
            list.insert(0, item);
        }
        self.save_comfy_workflows(&list)?;
        Ok(list)
    }

    pub fn delete_comfy_workflow(&self, workflow_id: &str) -> Result<Vec<ComfyWorkflowItem>> {
        let mut list = self.load_comfy_workflows();
        list.retain(|w| w.id != workflow_id);
        self.save_comfy_workflows(&list)?;
        Ok(list)
    }

    pub fn get_comfy_workflow(&self, workflow_id: &str) -> Option<ComfyWorkflowItem> {
        self.load_comfy_workflows()
            .into_iter()
            .find(|w| w.id == workflow_id || w.name == workflow_id)
    }

    pub fn load_settings(&self) -> AppSettings {
        let path = self.settings_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw) {
                if parsed.backup_dir.trim().is_empty() {
                    parsed.backup_dir = default_backup_dir();
                }
                parsed.capture_upload_limit_mb = parsed.capture_upload_limit_mb.clamp(16, 2048);
                parsed.capture_max_edge = parsed.capture_max_edge.clamp(256, 4096);
                parsed.auto_cleanup_days = parsed.auto_cleanup_days.clamp(1, 3650);
                parsed.context_padding_pct = parsed.context_padding_pct.clamp(0, 60);
                parsed.mask_feather_px = parsed.mask_feather_px.clamp(0, 64);
                let had_plaintext = decrypt_settings_from_disk(&mut parsed);
                let mut needs_save = had_plaintext;
                if parsed.builtin_seed_version < BUILTIN_SEED_VERSION {
                    let presets = builtin_domestic_profiles();
                    for existing in &mut parsed.profiles {
                        if existing.preset_tag == "runninghub"
                            && !existing.api_key.trim().is_empty()
                        {
                            if let Some(preset) =
                                presets.iter().find(|p| p.preset_tag == "runninghub")
                            {
                                // RunningHub 升级时同步为最新官方真实端点列表，同时完整保留用户 Key 与手动添加模型
                                let mut next_models = preset.image_models.clone();
                                for c in &existing.custom_models {
                                    if !next_models.iter().any(|x| x == c) {
                                        next_models.push(c.clone());
                                    }
                                }
                                existing.image_models = next_models.clone();
                                existing.all_models = next_models;
                                if existing.default_model.trim().is_empty()
                                    || existing.default_model == "nano-banana-pro"
                                    || existing.default_model == "rhart-image-n-pro-official"
                                {
                                    existing.default_model = preset.default_model.clone();
                                }
                            }
                        }
                        if existing.website_url.trim().is_empty() {
                            if let Some(url) = default_website_url_for_preset(
                                &existing.preset_tag,
                                &existing.base_url,
                            ) {
                                existing.website_url = url.to_string();
                            }
                        }
                    }
                    // v8 模板化迁移：清理旧版自动塞入且用户从未配置过的空内置种子，完整保留全部已配置实例
                    let active_id_snapshot = parsed.active_profile_id.clone();
                    let polish_id_snapshot = parsed.active_polish_profile_id.clone();
                    parsed.profiles.retain(|p| {
                        !is_legacy_unconfigured_seed(p, &active_id_snapshot, &polish_id_snapshot)
                    });
                    parsed.builtin_seed_version = BUILTIN_SEED_VERSION;
                    needs_save = true;
                }
                if parsed.profiles.is_empty() {
                    parsed.active_profile_id.clear();
                    parsed.active_polish_profile_id.clear();
                } else {
                    let ids: Vec<String> = parsed.profiles.iter().map(|p| p.id.clone()).collect();
                    if !ids.contains(&parsed.active_profile_id) {
                        parsed.active_profile_id = parsed
                            .profiles
                            .iter()
                            .find(|p| p.supports_image)
                            .map(|p| p.id.clone())
                            .unwrap_or_else(|| ids[0].clone());
                    }
                    if parsed.active_polish_profile_id.is_empty()
                        || !ids.contains(&parsed.active_polish_profile_id)
                    {
                        parsed.active_polish_profile_id = parsed
                            .profiles
                            .iter()
                            .find(|p| p.supports_text)
                            .map(|p| p.id.clone())
                            .unwrap_or_else(|| parsed.active_profile_id.clone());
                    }
                }
                if needs_save {
                    let _ = self.save_settings(&parsed);
                }
                return parsed;
            }
        }
        let defaults = AppSettings::default();
        let _ = self.save_settings(&defaults);
        defaults
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let disk = encrypt_settings_for_disk(settings);
        let json = serde_json::to_string_pretty(&disk)?;
        atomic_write(&self.settings_path(), json.as_bytes())?;
        Ok(())
    }

    /// 导出可跨电脑迁移的便携 API 配置文件（JSON，仅含供应商、模型与当前启用项）
    pub fn export_api_config(&self, settings: &AppSettings, path: &Path) -> Result<usize> {
        let bundle = ApiConfigExport {
            schema_version: 1,
            app: "Canvas Bridge PS".to_string(),
            exported_at: Utc::now().to_rfc3339(),
            active_profile_id: settings.active_profile_id.clone(),
            active_polish_profile_id: settings.active_polish_profile_id.clone(),
            profiles: settings.profiles.clone(),
        };
        let json = serde_json::to_string_pretty(&bundle)?;
        atomic_write(path, json.as_bytes())?;
        Ok(bundle.profiles.len())
    }

    /// 从导出的 API 配置文件（或旧版明文 settings.json）导入并合并供应商配置，本机落盘时自动 DPAPI 加密
    pub fn import_api_config(
        &self,
        current: &AppSettings,
        path: &Path,
    ) -> Result<ApiConfigImportResult> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("读取 API 配置文件失败: {:?}", path))?;
        let trimmed = raw.trim_start_matches('\u{feff}').trim();

        let (imported_profiles, imported_active, imported_polish): (
            Vec<ProviderProfile>,
            Option<String>,
            Option<String>,
        ) = if let Ok(bundle) = serde_json::from_str::<ApiConfigExport>(trimmed) {
            (
                bundle.profiles,
                if bundle.active_profile_id.trim().is_empty() {
                    None
                } else {
                    Some(bundle.active_profile_id)
                },
                if bundle.active_polish_profile_id.trim().is_empty() {
                    None
                } else {
                    Some(bundle.active_polish_profile_id)
                },
            )
        } else if let Ok(mut old_settings) = serde_json::from_str::<AppSettings>(trimmed) {
            let _ = decrypt_settings_from_disk(&mut old_settings);
            (
                old_settings.profiles,
                Some(old_settings.active_profile_id),
                Some(old_settings.active_polish_profile_id),
            )
        } else {
            return Err(anyhow!(
                "无法解析该 JSON 文件：请确认是由本软件「导出 API 配置」生成的文件"
            ));
        };

        if imported_profiles.is_empty() {
            return Err(anyhow!("配置文件中没有可用的供应商条目"));
        }

        let mut next = current.clone();
        let mut updated_count = 0usize;
        let mut added_count = 0usize;
        let total_in_file = imported_profiles.len();

        for mut incoming in imported_profiles {
            if incoming.api_key.trim().starts_with(DPAPI_PREFIX) {
                incoming.api_key = secret::decrypt_api_key(&incoming.api_key).unwrap_or_default();
            }
            if let Some(existing) = next.profiles.iter_mut().find(|p| p.id == incoming.id) {
                // 如果导入文件里某条自带 Key，完整更新；若导入项没填 Key 而本地已有 Key，保留本地 Key 避免被空白覆盖
                let incoming_has_key = !incoming.api_key.trim().is_empty();
                let local_key = existing.api_key.clone();
                let local_website_url = existing.website_url.clone();
                let local_custom_models = existing.custom_models.clone();
                let local_enabled_image = existing.enabled_image_models.clone();
                let local_enabled_text = existing.enabled_text_models.clone();
                let local_auth_code = existing.auth_code.clone();

                *existing = incoming;
                if !incoming_has_key && !local_key.trim().is_empty() {
                    existing.api_key = local_key;
                }
                if existing.website_url.trim().is_empty() {
                    if !local_website_url.trim().is_empty() {
                        existing.website_url = local_website_url;
                    } else if let Some(url) =
                        default_website_url_for_preset(&existing.preset_tag, &existing.base_url)
                    {
                        existing.website_url = url.to_string();
                    }
                }
                if existing.auth_code.trim().is_empty() && !local_auth_code.trim().is_empty() {
                    existing.auth_code = local_auth_code;
                }
                // 合并用户手动模型列表（去重并保留双方手动项）
                let mut merged_custom: Vec<String> = Vec::new();
                for m in existing
                    .custom_models
                    .iter()
                    .chain(local_custom_models.iter())
                {
                    let t = m.trim();
                    if !t.is_empty() && !merged_custom.iter().any(|x| x == t) {
                        merged_custom.push(t.to_string());
                    }
                }
                existing.custom_models = merged_custom;
                // 若导入项未配置启用模型筛选，保留本地已有筛选
                if existing.enabled_image_models.is_empty() && !local_enabled_image.is_empty() {
                    existing.enabled_image_models = local_enabled_image;
                }
                if existing.enabled_text_models.is_empty() && !local_enabled_text.is_empty() {
                    existing.enabled_text_models = local_enabled_text;
                }
                updated_count += 1;
            } else {
                // 跳过旧版导出文件中未配置的空内置种子，避免重新污染已配置列表
                if is_legacy_unconfigured_seed(&incoming, "", "") {
                    continue;
                }
                if incoming.website_url.trim().is_empty() {
                    if let Some(url) =
                        default_website_url_for_preset(&incoming.preset_tag, &incoming.base_url)
                    {
                        incoming.website_url = url.to_string();
                    }
                }
                next.profiles.push(incoming);
                added_count += 1;
            }
        }

        if let Some(aid) = imported_active {
            if next
                .profiles
                .iter()
                .any(|p| p.id == aid && p.supports_image)
            {
                next.active_profile_id = aid;
            }
        }
        if let Some(pid) = imported_polish {
            if next.profiles.iter().any(|p| p.id == pid && p.supports_text) {
                next.active_polish_profile_id = pid;
            }
        }

        self.save_settings(&next)?;
        Ok(ApiConfigImportResult {
            settings: next,
            total_in_file,
            updated_count,
            added_count,
        })
    }

    pub fn default_presets() -> Vec<PromptPreset> {
        vec![
            PromptPreset {
                id: "preset-local-recolor".to_string(),
                title: "局部改色锁形".to_string(),
                prompt: "仅将画面中的【目标部位】改为【目标颜色与柔和光泽】，严格保持原图轮廓形状、位置比例、原有画风笔触、环境光影与四周边缘完全不变，不缩放不平移，不改动其他任何区域。".to_string(),
            },
            PromptPreset {
                id: "preset-local-replace".to_string(),
                title: "局部替换锁形".to_string(),
                prompt: "仅将【原物体】替换为【新物体】，严格贴合原图透视角度、大小比例、光影方向与绘画风格；替换区以外的所有主体轮廓、背景细节与画面边缘保持原图完全不变。".to_string(),
            },
            PromptPreset {
                id: "preset-local-remove".to_string(),
                title: "无痕消除杂物".to_string(),
                prompt: "干净移除画面中的【多余物体/水印/杂物】，根据周围纹理、线条结构与环境光影自然无痕补全背景，严格保持其余主体形状、位置与四周边缘完全不变。".to_string(),
            },
            PromptPreset {
                id: "preset-relight".to_string(),
                title: "无痕融合补全".to_string(),
                prompt: "保持原图构图、轮廓比例、原有画风与光影方向自然一致，边缘无接缝融合过渡，不改变未修改区域的细节与色调。".to_string(),
            },
            PromptPreset {
                id: "preset-portrait-retouch".to_string(),
                title: "人像自然微修".to_string(),
                prompt: "自然去除皮肤瑕疵、油光与杂毛，保留真实皮肤纹理与通透感，严格保持人物五官形状、表情、发型、肤色基调与原图构图完全不变。".to_string(),
            },
            PromptPreset {
                id: "preset-relight-local".to_string(),
                title: "局部光影重塑".to_string(),
                prompt: "按【柔和侧光/顶光】方向重新协调局部受光与投影层次，增强立体感与材质质感，严格保持物体几何形状、原画风、位置与四周边缘完全不变。".to_string(),
            },
            PromptPreset {
                id: "preset-upscale-detail".to_string(),
                title: "高清细节修复".to_string(),
                prompt: "在严格锁定原图轮廓、线条走势、构图比例与原始画风的前提下，修复模糊与压缩噪点，提升边缘锐度与局部纹理清晰度，不增删任何画面元素。".to_string(),
            },
            PromptPreset {
                id: "preset-studio".to_string(),
                title: "商业棚拍精修".to_string(),
                prompt: "高端商业产品摄影质感，柔和主光与干净轮廓高光，精细还原材质纹理与自然阴影，主体外形、文字结构与比例严格保持原图不变。".to_string(),
            },
        ]
    }

    pub fn load_presets(&self) -> Vec<PromptPreset> {
        if let Ok(raw) = fs::read_to_string(self.presets_path()) {
            if let Ok(list) = serde_json::from_str::<Vec<PromptPreset>>(&raw) {
                return list;
            }
        }
        Self::default_presets()
    }

    pub fn save_presets(&self, presets: &[PromptPreset]) -> Result<()> {
        let json = serde_json::to_string_pretty(presets)?;
        atomic_write(&self.presets_path(), json.as_bytes())?;
        Ok(())
    }

    pub fn load_history(&self) -> Vec<GenerationTask> {
        if let Ok(raw) = fs::read_to_string(self.history_path()) {
            if let Ok(mut list) = serde_json::from_str::<Vec<GenerationTask>>(&raw) {
                list.truncate(HISTORY_LIMIT);
                // 零拷贝协议升级：只要磁盘上还存在图片文件，就把历史项升级为轻量 cbimg URL，彻底释放内存与 IPC 载荷
                for task in &mut list {
                    for img in &mut task.results {
                        if self.has_image(&img.id) {
                            img.preview_data_url = Self::image_protocol_url(&img.id, Some(360));
                            img.thumb_data_url = img.preview_data_url.clone();
                        }
                    }
                }
                return list;
            }
        }
        vec![]
    }

    pub fn load_prompt_history(&self) -> Vec<PromptHistoryItem> {
        if let Ok(raw) = fs::read_to_string(self.prompt_history_path()) {
            if let Ok(mut list) = serde_json::from_str::<Vec<PromptHistoryItem>>(&raw) {
                list.truncate(PROMPT_HISTORY_LIMIT);
                return list;
            }
        }
        vec![]
    }

    pub fn save_prompt_history(&self, items: &[PromptHistoryItem]) -> Result<()> {
        let json = serde_json::to_string_pretty(
            &items.iter().take(PROMPT_HISTORY_LIMIT).collect::<Vec<_>>(),
        )?;
        atomic_write(&self.prompt_history_path(), json.as_bytes())?;
        Ok(())
    }

    pub fn save_history(&self, tasks: &[GenerationTask]) -> Result<()> {
        // 持久化时只保存轻量 cbimg URL（不再内联整张 PNG/JPEG Base64），让 history.json 从数百 KB 降到 ~20 KB
        let mut items = Vec::new();
        for task in tasks.iter().take(HISTORY_LIMIT) {
            let mut value = serde_json::to_value(task)?;
            if let Some(results) = value.get_mut("results").and_then(|r| r.as_array_mut()) {
                for img in results.iter_mut() {
                    let img_id = img
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let thumb = img
                        .get("thumbDataUrl")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if let Some(obj) = img.as_object_mut() {
                        obj.remove("thumbDataUrl");
                        if !img_id.is_empty() && self.has_image(&img_id) {
                            obj.insert(
                                "previewDataUrl".to_string(),
                                serde_json::Value::String(Self::image_protocol_url(
                                    &img_id,
                                    Some(360),
                                )),
                            );
                        } else if !thumb.is_empty() {
                            obj.insert(
                                "previewDataUrl".to_string(),
                                serde_json::Value::String(thumb),
                            );
                        }
                    }
                }
            }
            items.push(value);
        }
        let json = serde_json::to_string(&items)?;
        atomic_write(&self.history_path(), json.as_bytes())?;
        Ok(())
    }

    /// 写入图片到备份目录下的 .cache；备份目录不可写时才回退到旧的 C 盘缓存
    pub fn save_png(&self, id: &str, bytes: &[u8]) -> Result<PathBuf> {
        let safe = sanitize_image_id(id);
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(cache) = self.cache_dir() {
            candidates.push(cache.join(format!("{}.png", safe)));
        }
        candidates.push(self.images_dir.join(format!("{}.png", safe)));
        let mut last_err: Option<std::io::Error> = None;
        for path in candidates {
            if let Some(parent) = path.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    last_err = Some(e);
                    continue;
                }
            }
            match fs::write(&path, bytes) {
                Ok(_) => {
                    self.register_path(id, &path);
                    return Ok(path);
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(anyhow!("保存图片失败: {:?}", last_err))
    }

    pub fn read_png(&self, id: &str) -> Result<Vec<u8>> {
        let safe = sanitize_image_id(id);
        if let Some(path) = self.lookup_path(id) {
            if let Ok(bytes) = fs::read(&path) {
                return Ok(bytes);
            }
        }
        if let Some(cache) = self.cache_dir() {
            let p = cache.join(format!("{}.png", safe));
            if p.is_file() {
                let bytes = fs::read(&p).with_context(|| format!("Image not found: {:?}", p))?;
                self.register_path(id, &p);
                return Ok(bytes);
            }
        }
        let legacy = self.images_dir.join(format!("{}.png", safe));
        if legacy.is_file() {
            let bytes =
                fs::read(&legacy).with_context(|| format!("Image not found: {:?}", legacy))?;
            self.register_path(id, &legacy);
            return Ok(bytes);
        }
        if let Some(root) = self.backup_base() {
            let filename = format!("{}.png", safe);
            let mut visited = 0usize;
            if let Some(found) = find_file_in_tree(&root, &filename, 4, &mut visited) {
                let bytes =
                    fs::read(&found).with_context(|| format!("Image not found: {:?}", found))?;
                self.register_path(id, &found);
                return Ok(bytes);
            }
        }
        Err(anyhow!("Image not found: {}", id))
    }

    pub fn remove_image(&self, id: &str) {
        let safe = sanitize_image_id(id);
        let mut current = self.lookup_path(id).filter(|p| p.is_file());
        if current.is_none() {
            if let Some(cache) = self.cache_dir() {
                let p = cache.join(format!("{}.png", safe));
                if p.is_file() {
                    current = Some(p);
                }
            }
        }
        if current.is_none() {
            let p = self.images_dir.join(format!("{}.png", safe));
            if p.is_file() {
                current = Some(p);
            }
        }
        match current {
            Some(path) => {
                if self.is_cache_or_legacy_path(&path) {
                    let _ = fs::remove_file(&path);
                    self.forget_path(id);
                }
                // 已归档到 日期/原图名 下的备份图片保留，避免清理历史时误删归档
            }
            None => self.forget_path(id),
        }
    }

    /// 清理备份目录下的 .cache 与旧 C 盘缓存中不再被历史记录引用的文件
    pub fn prune_images_except(&self, keep: &HashSet<String>) {
        let mut removed_paths: Vec<PathBuf> = Vec::new();
        let dirs = [self.cache_dir(), Some(self.images_dir.clone())];
        for dir in dirs.into_iter().flatten() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !keep.contains(stem) && fs::remove_file(&path).is_ok() {
                    removed_paths.push(path);
                }
            }
        }
        // 同步清理 .cache/thumbs 中已无引用的缩略图缓存
        if let Some(cache) = self.cache_dir() {
            let thumbs_dir = cache.join("thumbs");
            if let Ok(entries) = fs::read_dir(&thumbs_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        let base_id = stem.rsplit_once("_w").map(|(id, _)| id).unwrap_or(stem);
                        if !keep.contains(base_id) {
                            let _ = fs::remove_file(&path);
                        }
                    }
                }
            }
        }
        if !removed_paths.is_empty() {
            {
                let mut map = self.image_index.write().unwrap_or_else(|e| e.into_inner());
                map.retain(|_, p| !removed_paths.iter().any(|removed| paths_equal(p, removed)));
            }
            self.save_index();
        }
        let _ = fs::remove_dir(&self.images_dir);
    }

    /// 启动时把旧版本留在 C 盘 AppData\images 的图片迁移到备份目录
    pub fn migrate_legacy_images(&self, tasks: &[GenerationTask], backup_dir: &str) {
        if !self.images_dir.is_dir() {
            return;
        }
        let base = if backup_dir.trim().is_empty() {
            default_backup_dir()
        } else {
            backup_dir.trim().to_string()
        };
        let cache_dir = PathBuf::from(&base).join(".cache");
        let mut capture_ids: HashSet<String> = HashSet::new();
        let mut result_targets: HashMap<String, PathBuf> = HashMap::new();
        for task in tasks {
            if let Some(cid) = &task.capture_id {
                capture_ids.insert(cid.clone());
            }
            let dir = self.task_backup_dir(&base, task);
            for img in &task.results {
                result_targets
                    .entry(img.id.clone())
                    .or_insert_with(|| dir.join(format!("{}.png", sanitize_image_id(&img.id))));
            }
        }
        let Ok(entries) = fs::read_dir(&self.images_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let id = stem.to_string();
            if capture_ids.contains(&id) {
                let target = cache_dir.join(format!("{}.png", sanitize_image_id(&id)));
                if move_file_into_place(&path, &target).is_ok() {
                    self.register_path(&id, &target);
                }
            } else if let Some(target) = result_targets.get(&id).cloned() {
                if move_file_into_place(&path, &target).is_ok() {
                    self.register_path(&id, &target);
                }
            } else {
                let _ = fs::remove_file(&path);
                self.forget_path(&id);
            }
        }
        let _ = fs::remove_dir(&self.images_dir);
    }

    fn relocate_image_to(&self, id: &str, target: &Path) -> Result<()> {
        let safe = sanitize_image_id(id);
        let current = self
            .lookup_path(id)
            .filter(|p| p.is_file())
            .or_else(|| {
                self.cache_dir()
                    .map(|cache| cache.join(format!("{}.png", safe)))
                    .filter(|p| p.is_file())
            })
            .or_else(|| {
                let p = self.images_dir.join(format!("{}.png", safe));
                if p.is_file() {
                    Some(p)
                } else {
                    None
                }
            })
            .ok_or_else(|| anyhow!("Image not found: {}", id))?;
        if paths_equal(&current, target) {
            self.register_path(id, target);
            return Ok(());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        if target.is_file() {
            if self.is_cache_or_legacy_path(&current) {
                let _ = fs::remove_file(&current);
            }
            self.register_path(id, target);
            return Ok(());
        }
        move_file_into_place(&current, target)?;
        self.register_path(id, target);
        Ok(())
    }

    /// 某条历史记录对应的备份文件夹（不保证已存在）
    pub fn task_backup_dir(&self, backup_dir: &str, task: &GenerationTask) -> PathBuf {
        let source = task.source_name.as_deref().unwrap_or("文生图");
        PathBuf::from(backup_dir.trim())
            .join(task_date_folder(&task.created_at))
            .join(sanitize_source_name(source))
    }

    fn backup_folder(&self, backup_dir: &str, date: &str, source_name: &str) -> Result<PathBuf> {
        let root = backup_dir.trim();
        if root.is_empty() {
            return Err(anyhow!("未设置备份目录"));
        }
        let folder = sanitize_source_name(source_name);
        let dir = PathBuf::from(root).join(date).join(folder);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// 把模型 ID 规范化为适合做文件名的清晰标签（支持 RunningHub 中文名、自定义「中文 | 路径」、本地 SD 去后缀）
    fn friendly_model_filename_label(raw_model: &str) -> String {
        let trimmed = raw_model.trim();
        if trimmed.is_empty() {
            return "AI生图".to_string();
        }
        if let Some((left, _)) = trimmed.split_once('|') {
            let l = left.trim();
            if !l.is_empty() {
                return sanitize_component(l);
            }
        }
        let lower = trimmed.to_ascii_lowercase();
        let rh_friendly = match lower.as_str() {
            "rhart-image-n-pro-official/edit" => Some("全能图片PRO-图生图"),
            "rhart-image-n-pro-official/text-to-image" => Some("全能图片PRO-文生图"),
            "rhart-image-n-g31-flash-official/image-to-image" => Some("全能图片2-图生图"),
            "rhart-image-n-g31-flash-official/text-to-image" => Some("全能图片2-文生图"),
            "rhart-image-n-g31-flash/image-to-image" => Some("全能图片2通用-图生图"),
            "rhart-image-n-g31-flash/text-to-image" => Some("全能图片2通用-文生图"),
            "rhart-image-v1-official/text-to-image" => Some("全能图片1.5-文生图"),
            "rhart-image/f-2-dev/edit" => Some("Flux2-图生图"),
            "rhart-image-g-2-official/image-to-image" => Some("全能图片G2-图生图"),
            "rhart-image-g-2-official/text-to-image" => Some("全能图片G2-文生图"),
            "qwen-image-edit" => Some("千问图像编辑"),
            "seedream-v4" => Some("即梦Seedream-V4"),
            _ => None,
        };
        if let Some(zh) = rh_friendly {
            return zh.to_string();
        }

        // 本地 SD 模型名去掉 "[hash]" 与 ".safetensors" / ".ckpt" 后缀
        let mut base = trimmed;
        if let Some(pos) = base.find(" [") {
            base = base[..pos].trim();
        }
        for ext in [".safetensors", ".ckpt", ".pt"] {
            if base.to_ascii_lowercase().ends_with(ext) {
                base = &base[..base.len() - ext.len()];
                break;
            }
        }
        // 去掉厂商前缀（如 "black-forest-labs/FLUX-1.1-pro" → "FLUX-1.1-pro"）
        if let Some((_, tail)) = base.rsplit_once('/') {
            if !tail.trim().is_empty() {
                base = tail.trim();
            }
        }
        let cleaned: String = base
            .chars()
            .map(|c| match c {
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
                c if c.is_control() => '-',
                c => c,
            })
            .collect();
        let cleaned = cleaned.trim().trim_matches(['.', '-', '_']).trim();
        if cleaned.is_empty() {
            "AI生图".to_string()
        } else if cleaned.chars().count() > 48 {
            cleaned.chars().take(48).collect()
        } else {
            cleaned.to_string()
        }
    }

    /// 解析文件夹中已有的序号前缀（如 `001_模型名.png` → Some(1)）
    fn parse_numbered_png_seq(file_name: &str) -> Option<u32> {
        if !file_name.to_ascii_lowercase().ends_with(".png") {
            return None;
        }
        let (prefix, _) = file_name.split_once('_')?;
        if prefix.is_empty() || !prefix.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        prefix.parse::<u32>().ok()
    }

    fn format_resolution_suffix(tier: &str) -> String {
        let upper = tier.trim().to_ascii_uppercase();
        if matches!(upper.as_str(), "1K" | "2K" | "4K") {
            format!("_{}", upper)
        } else {
            String::new()
        }
    }

    fn next_numbered_png_path(dir: &Path, model_label: &str, tier_suffix: &str) -> PathBuf {
        let mut max_seq: u32 = 0;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    if let Some(seq) = Self::parse_numbered_png_seq(name) {
                        if seq > max_seq {
                            max_seq = seq;
                        }
                    }
                }
            }
        }
        let mut seq = max_seq.saturating_add(1).max(1);
        loop {
            let candidate = dir.join(format!("{:03}_{}{}.png", seq, model_label, tier_suffix));
            let crop_candidate = dir.join(format!(
                "{:03}_{}{}_选区.png",
                seq, model_label, tier_suffix
            ));
            if !candidate.exists() && !crop_candidate.exists() {
                return candidate;
            }
            seq = seq.saturating_add(1);
        }
    }

    fn paired_crop_path_for(gen_file: &Path) -> Option<PathBuf> {
        let stem = gen_file.file_stem()?.to_str()?;
        let parent = gen_file.parent()?;
        Some(parent.join(format!("{}_选区.png", stem)))
    }

    fn dir_stats(path: &Path) -> (usize, u64) {
        let mut files = 0usize;
        let mut bytes = 0u64;
        let Ok(entries) = fs::read_dir(path) else {
            return (0, 0);
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let (f, b) = Self::dir_stats(&p);
                files += f;
                bytes = bytes.saturating_add(b);
            } else if let Ok(meta) = entry.metadata() {
                files += 1;
                bytes = bytes.saturating_add(meta.len());
            }
        }
        (files, bytes)
    }

    fn forget_index_under_dir(&self, removed_dir: &Path) {
        let changed = {
            let mut map = self.image_index.write().unwrap_or_else(|e| e.into_inner());
            let before = map.len();
            map.retain(|_, p| {
                #[cfg(windows)]
                {
                    let ps = p.to_string_lossy().to_ascii_lowercase();
                    let ds = removed_dir.to_string_lossy().to_ascii_lowercase();
                    let prefix = if ds.ends_with('\\') {
                        ds
                    } else {
                        format!("{}\\", ds)
                    };
                    !ps.starts_with(&prefix) && ps != prefix.trim_end_matches('\\')
                }
                #[cfg(not(windows))]
                {
                    !p.starts_with(removed_dir)
                }
            });
            map.len() != before
        };
        if changed {
            self.save_index();
        }
    }

    /// 自动清理超过保留天数的 `YYYY-MM-DD` 备份目录（自动保护已收藏任务所在子目录，绝不碰 `.cache` 或非日期目录）
    pub fn cleanup_expired_backups(
        &self,
        backup_dir: &str,
        retention_days: u32,
        favorite_tasks: &[GenerationTask],
    ) -> Result<BackupCleanupResult> {
        let root_str = backup_dir.trim();
        if root_str.is_empty() {
            return Ok(BackupCleanupResult::default());
        }
        let root = PathBuf::from(root_str);
        if !root.is_dir() {
            return Ok(BackupCleanupResult::default());
        }
        let days = retention_days.clamp(1, 3650) as i64;
        let today = Local::now().date_naive();
        let cutoff = today - Duration::days(days);
        self.cleanup_expired_backups_before(&root, cutoff, favorite_tasks)
    }

    fn cleanup_expired_backups_before(
        &self,
        root: &Path,
        cutoff: NaiveDate,
        favorite_tasks: &[GenerationTask],
    ) -> Result<BackupCleanupResult> {
        let mut protected_dirs: Vec<PathBuf> = Vec::new();
        for t in favorite_tasks {
            if t.favorite {
                let source = t.source_name.as_deref().unwrap_or("文生图");
                let dir = root
                    .join(task_date_folder(&t.created_at))
                    .join(sanitize_source_name(source));
                protected_dirs.push(dir);
            }
        }
        let is_protected = |p: &Path| protected_dirs.iter().any(|pd| paths_equal(pd, p));

        let mut res = BackupCleanupResult::default();
        let Ok(entries) = fs::read_dir(root) else {
            return Ok(res);
        };
        for entry in entries.flatten() {
            let date_dir = entry.path();
            if !date_dir.is_dir() {
                continue;
            }
            let Some(name) = date_dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(folder_date) = NaiveDate::parse_from_str(name, "%Y-%m-%d") else {
                continue;
            };
            if folder_date >= cutoff {
                continue;
            }

            // 检查该过期日期目录下是否存在受收藏保护的子目录
            let has_protected_child = protected_dirs.iter().any(|pd| {
                pd.parent()
                    .map(|p| paths_equal(p, &date_dir))
                    .unwrap_or(false)
            });

            if !has_protected_child {
                let (files, bytes) = Self::dir_stats(&date_dir);
                if fs::remove_dir_all(&date_dir).is_ok() {
                    self.forget_index_under_dir(&date_dir);
                    res.removed_folders += 1;
                    res.removed_files += files;
                    res.freed_bytes = res.freed_bytes.saturating_add(bytes);
                }
            } else if let Ok(children) = fs::read_dir(&date_dir) {
                let mut remaining_children = 0usize;
                for child in children.flatten() {
                    let cp = child.path();
                    if cp.is_dir() && is_protected(&cp) {
                        res.skipped_favorite_folders += 1;
                        remaining_children += 1;
                        continue;
                    }
                    if cp.is_dir() {
                        let (files, bytes) = Self::dir_stats(&cp);
                        if fs::remove_dir_all(&cp).is_ok() {
                            self.forget_index_under_dir(&cp);
                            res.removed_folders += 1;
                            res.removed_files += files;
                            res.freed_bytes = res.freed_bytes.saturating_add(bytes);
                        } else {
                            remaining_children += 1;
                        }
                    } else if let Ok(meta) = child.metadata() {
                        if fs::remove_file(&cp).is_ok() {
                            self.forget_index_for_file(&cp);
                            res.removed_files += 1;
                            res.freed_bytes = res.freed_bytes.saturating_add(meta.len());
                        } else {
                            remaining_children += 1;
                        }
                    }
                }
                if remaining_children == 0 {
                    let _ = fs::remove_dir(&date_dir);
                }
            }
        }
        Ok(res)
    }

    /// 备份完整的 P 图原图到 <root>/<日期>/<原图名>/000_原图.png
    pub fn backup_capture_image(
        &self,
        backup_dir: &str,
        captured: &CapturedImage,
    ) -> Result<PathBuf> {
        let date = Local::now().format("%Y-%m-%d").to_string();
        let dir = self.backup_folder(backup_dir, &date, &captured.doc_title)?;
        let bytes = self.read_png(&captured.id)?;
        let file = dir.join("000_原图.png");
        fs::write(&file, bytes)?;
        // 清掉旧版本按选区裁图备份的 original_<id>.png 与旧英文 original.png
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if (name == "original.png" || name.starts_with("original_"))
                    && name.ends_with(".png")
                {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        Ok(file)
    }

    /// 备份 AI 生成图（按 `001_<模型名>_<清晰度>.png` 递增序号命名；开启 save_selection_crop 时同序号保存 `_选区.png` 一一对应）并写入/更新任务 JSON
    pub fn backup_generated_image(
        &self,
        backup_dir: &str,
        task: &GenerationTask,
        image_id: &str,
        prune_older: bool,
        save_selection_crop: bool,
    ) -> Result<PathBuf> {
        let source = task.source_name.as_deref().unwrap_or("文生图");
        let date = task_date_folder(&task.created_at);
        let dir = self.backup_folder(backup_dir, &date, source)?;

        // 若该 image_id 已经归档到当前目标目录中，直接沿用原序号文件，避免重复生成新序号
        let existing_in_dir = self.lookup_path(image_id).filter(|p| {
            p.is_file()
                && p.parent()
                    .map(|parent| paths_equal(parent, &dir))
                    .unwrap_or(false)
        });
        let file = if let Some(existing) = existing_in_dir {
            existing
        } else {
            let item_model = task
                .results
                .iter()
                .find(|r| r.id == image_id)
                .map(|r| r.model.trim())
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| task.model.trim());
            let model_label = Self::friendly_model_filename_label(item_model);
            let tier_suffix = Self::format_resolution_suffix(&task.resolution_tier);
            Self::next_numbered_png_path(&dir, &model_label, &tier_suffix)
        };
        let archived_file_name = file
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{}.png", sanitize_image_id(image_id)));

        // 图片本体已经在备份目录的 .cache 中，这里直接移动到 日期/原图名 归档目录，不再复制
        self.relocate_image_to(image_id, &file)?;

        // 可选：把本次调用对应的选区裁剪输入图按同序号 `<序号>_<模型>_<清晰度>_选区.png` 一一对应留存
        let mut archived_crop_name: Option<String> = None;
        if save_selection_crop {
            if let Some(ref cid) = task.capture_id {
                if let Some(crop_path) = Self::paired_crop_path_for(&file) {
                    if !crop_path.is_file() {
                        if let Ok(crop_bytes) = self.read_png(cid) {
                            if fs::write(&crop_path, crop_bytes).is_ok() {
                                archived_crop_name = crop_path
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .map(|s| s.to_string());
                            }
                        }
                    } else {
                        archived_crop_name = crop_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_string());
                    }
                }
            }
        }

        let record_path = dir.join(format!("{}.json", sanitize_component(&task.id)));
        let doc = fs::read_to_string(&record_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        let mut images: Vec<serde_json::Value> = doc
            .get("images")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let img_value = serde_json::Value::String(image_id.to_string());
        if !images.contains(&img_value) {
            images.push(img_value);
        }
        let mut files: Vec<String> = doc
            .get("files")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if !files.iter().any(|f| f == &archived_file_name) {
            files.push(archived_file_name.clone());
        }
        let mut crop_files: Vec<String> = doc
            .get("cropFiles")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(ref cn) = archived_crop_name {
            if !crop_files.iter().any(|f| f == cn) {
                crop_files.push(cn.clone());
            }
        }
        let prev_placed = doc.get("placed").and_then(|v| v.as_bool()).unwrap_or(false);
        let record = serde_json::json!({
            "taskId": task.id,
            "sourceName": source,
            "provider": task.profile_name,
            "model": task.model,
            "resolutionTier": task.resolution_tier,
            "prompt": task.prompt,
            "createdAt": task.created_at,
            "placed": prev_placed || task.placed,
            "bounds": task.capture_bounds,
            "images": images,
            "files": files,
            "cropFiles": crop_files,
            "items": task
                .results
                .iter()
                .map(|r| {
                    let archived_path = self.lookup_path(&r.id);
                    let fname = archived_path
                        .as_ref()
                        .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()));
                    let crop_fname = archived_path
                        .as_ref()
                        .and_then(|p| Self::paired_crop_path_for(p))
                        .filter(|p| p.is_file())
                        .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()));
                    serde_json::json!({
                        "id": r.id,
                        "file": fname,
                        "cropFile": crop_fname,
                        "model": r.model,
                        "provider": r.provider_name,
                    })
                })
                .collect::<Vec<_>>(),
        });
        atomic_write(
            &record_path,
            serde_json::to_string_pretty(&record)
                .unwrap_or_default()
                .as_bytes(),
        )?;

        if prune_older {
            let mut keep_files: std::collections::HashSet<String> = files.into_iter().collect();
            for cf in crop_files {
                keep_files.insert(cf);
            }
            keep_files.insert(archived_file_name);
            if let Some(cn) = archived_crop_name {
                keep_files.insert(cn);
            }
            for r in &task.results {
                if let Some(p) = self.lookup_path(&r.id) {
                    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                        keep_files.insert(name.to_string());
                    }
                    if let Some(cp) = Self::paired_crop_path_for(&p) {
                        if let Some(cname) = cp.file_name().and_then(|s| s.to_str()) {
                            keep_files.insert(cname.to_string());
                        }
                    }
                }
            }
            let current_record = format!("{}.json", sanitize_component(&task.id));
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if name == current_record || name == "000_原图.png" || name == "original.png"
                    {
                        continue;
                    }
                    let is_generated_png = (name.starts_with("gen_") && name.ends_with(".png"))
                        || Self::parse_numbered_png_seq(name)
                            .map(|s| s >= 1)
                            .unwrap_or(false);
                    if name.starts_with("task_") && name.ends_with(".json") {
                        let _ = fs::remove_file(&path);
                    } else if is_generated_png
                        && !keep_files.contains(name)
                        && fs::remove_file(&path).is_ok()
                    {
                        self.forget_index_for_file(&path);
                    }
                }
            }
        }
        Ok(file)
    }

    /// 返回 Tauri 自定义协议零拷贝图片 URL（Windows 下为 http://cbimg.localhost/{id}，其它平台为 cbimg://localhost/{id}）
    pub fn image_protocol_url(id: &str, max_width: Option<u32>) -> String {
        let safe = sanitize_image_id(id);
        #[cfg(windows)]
        let base = format!("http://cbimg.localhost/{}", safe);
        #[cfg(not(windows))]
        let base = format!("cbimg://localhost/{}", safe);
        match max_width {
            Some(w) if w > 0 => format!("{}?w={}", base, w),
            _ => base,
        }
    }

    pub fn has_image(&self, id: &str) -> bool {
        let safe = sanitize_image_id(id);
        if safe.is_empty() {
            return false;
        }
        if let Some(path) = self.lookup_path(id) {
            if path.is_file() {
                return true;
            }
        }
        if let Some(cache) = self.cache_dir() {
            if cache.join(format!("{}.png", safe)).is_file() {
                return true;
            }
        }
        self.images_dir.join(format!("{}.png", safe)).is_file()
    }

    /// 高速 PNG 编码（CompressionType::Fast + FilterType::Sub），较默认 zlib L6 + Adaptive 快 8~15 倍
    pub fn encode_pixels_fast_png(
        width: u32,
        height: u32,
        channels: u8,
        raw: &[u8],
    ) -> Result<Vec<u8>> {
        let expected = (width as usize) * (height as usize) * (channels as usize);
        if raw.len() < expected {
            return Err(anyhow!(
                "像素长度不足: got {}, expected {}",
                raw.len(),
                expected
            ));
        }
        let color_type = match channels {
            4 => image::ExtendedColorType::Rgba8,
            3 => image::ExtendedColorType::Rgb8,
            _ => return Err(anyhow!("暂不支持通道数: {}", channels)),
        };
        let mut png_buf = Vec::with_capacity((expected / 3).max(4096));
        let encoder =
            PngEncoder::new_with_quality(&mut png_buf, CompressionType::Fast, FilterType::Sub);
        encoder.write_image(&raw[..expected], width, height, color_type)?;
        Ok(png_buf)
    }

    /// 将 8 位灰度蒙版编码为快速 PNG（CompressionType::Fast + FilterType::Sub）
    pub fn encode_gray8_fast_png(width: u32, height: u32, gray: &[u8]) -> Result<Vec<u8>> {
        if width == 0 || height == 0 {
            return Err(anyhow!("蒙版宽高必须大于 0"));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| anyhow!("蒙版尺寸过大"))?;
        if gray.len() < expected {
            return Err(anyhow!(
                "蒙版灰度数据长度不足: got {}, expected {}",
                gray.len(),
                expected
            ));
        }
        let mut png_buf = Vec::with_capacity((expected / 4).max(4096));
        let encoder =
            PngEncoder::new_with_quality(&mut png_buf, CompressionType::Fast, FilterType::Sub);
        encoder.write_image(
            &gray[..expected],
            width,
            height,
            image::ExtendedColorType::L8,
        )?;
        Ok(png_buf)
    }

    /// 读取蒙版 PNG 并转成灰度图，按目标尺寸（1~16384）重采样为原始 Gray8 字节；同时返回原始宽高
    pub fn read_mask_as_gray8_resized(
        &self,
        mask_id: &str,
        target_w: u32,
        target_h: u32,
    ) -> Result<(u32, u32, Vec<u8>)> {
        let png_bytes = self.read_png(mask_id)?;
        let img = image::load_from_memory(&png_bytes)
            .map_err(|e| anyhow!("蒙版 PNG 解析失败: {}", e))?
            .to_luma8();
        let (orig_w, orig_h) = img.dimensions();
        let target_w = target_w.clamp(1, 16384);
        let target_h = target_h.clamp(1, 16384);
        if orig_w == target_w && orig_h == target_h {
            return Ok((orig_w, orig_h, img.into_raw()));
        }
        let resized = image::imageops::resize(
            &img,
            target_w,
            target_h,
            image::imageops::FilterType::Triangle,
        );
        Ok((orig_w, orig_h, resized.into_raw()))
    }

    /// 判断蒙版 PNG 是否包含有意义的局部蒙版区域（既有较暗像素也有较亮像素）
    pub fn mask_has_transparency(png_bytes: &[u8]) -> bool {
        let Ok(img) = image::load_from_memory(png_bytes) else {
            return false;
        };
        let luma = img.to_luma8();
        let mut has_dark = false;
        let mut has_light = false;
        for &pixel in luma.as_raw() {
            if pixel < 250 {
                has_dark = true;
            }
            if pixel > 5 {
                has_light = true;
            }
            if has_dark && has_light {
                return true;
            }
        }
        false
    }

    /// 供 `cbimg` 协议零拷贝读取：原图直出 PNG；带 `max_width` 时优先命中 `.cache/thumbs` 磁盘缓存，未命中则按需生成并落盘
    pub fn read_image_for_protocol(
        &self,
        id: &str,
        max_width: Option<u32>,
    ) -> Result<(Vec<u8>, &'static str)> {
        let safe = sanitize_image_id(id);
        if safe.is_empty() {
            return Err(anyhow!("无效的图片 ID"));
        }
        let Some(target_w) = max_width.map(|w| w.clamp(64, 1600)) else {
            let bytes = self.read_png(&safe)?;
            return Ok((bytes, "image/png"));
        };

        let thumb_path = self
            .cache_dir()
            .unwrap_or_else(|| self.images_dir.clone())
            .join("thumbs")
            .join(format!("{}_w{}.jpg", safe, target_w));

        if let Ok(cached) = fs::read(&thumb_path) {
            if !cached.is_empty() {
                return Ok((cached, "image/jpeg"));
            }
        }

        let png_bytes = self.read_png(&safe)?;
        if let Ok(img) = image::load_from_memory(&png_bytes) {
            if img.width() <= target_w && img.height() <= target_w {
                return Ok((png_bytes, "image/png"));
            }
            let thumb = image::DynamicImage::ImageRgb8(img.thumbnail(target_w, target_w).to_rgb8());
            let mut out: Vec<u8> = Vec::new();
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 86);
            if encoder.encode_image(&thumb).is_ok() && !out.is_empty() {
                if let Some(parent) = thumb_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(&thumb_path, &out);
                return Ok((out, "image/jpeg"));
            }
        }
        Ok((png_bytes, "image/png"))
    }

    pub fn make_preview_data_url(png_bytes: &[u8]) -> String {
        let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
        format!("data:image/png;base64,{}", b64)
    }

    /// 生成小尺寸 JPEG 缩略图，供旧数据回退使用
    #[allow(dead_code)]
    pub fn make_thumb_data_url(png_bytes: &[u8], max_edge: u32) -> String {
        if let Ok(img) = image::load_from_memory(png_bytes) {
            let thumb = image::DynamicImage::ImageRgb8(img.thumbnail(max_edge, max_edge).to_rgb8());
            let mut out: Vec<u8> = Vec::new();
            if thumb
                .write_to(
                    &mut std::io::Cursor::new(&mut out),
                    image::ImageFormat::Jpeg,
                )
                .is_ok()
            {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&out);
                return format!("data:image/jpeg;base64,{}", b64);
            }
        }
        Self::make_preview_data_url(png_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GeneratedImage, TaskStatus};

    fn sample_task(gen_id: &str) -> GenerationTask {
        GenerationTask {
            id: "task_unit_test".to_string(),
            created_at: "2026-12-25T08:00:00+00:00".to_string(),
            profile_name: "Test".to_string(),
            model: "test-model".to_string(),
            prompt: "test".to_string(),
            status: TaskStatus::Succeeded,
            status_text: "ok".to_string(),
            error: None,
            results: vec![GeneratedImage {
                id: gen_id.to_string(),
                width: 64,
                height: 64,
                preview_data_url: String::new(),
                thumb_data_url: String::new(),
                model: "test-model".to_string(),
                provider_name: "Test".to_string(),
            }],
            capture_id: None,
            capture_bounds: None,
            capture_doc_id: None,
            source_name: Some("sample.jpg".to_string()),
            selection_bounds: None,
            mask_image_id: None,
            profile_id: "profile-test".to_string(),
            slots: vec![],
            aspect_ratio: "auto".to_string(),
            resolution_tier: "1K".to_string(),
            count: 1,
            auto_place: false,
            fit_mode: "selection".to_string(),
            placed: false,
            placed_layer_id: None,
            duration_ms: None,
            favorite: false,
            favorite_group: String::new(),
        }
    }

    #[test]
    fn test_upsert_comfy_workflow_rejects_duplicate_names() {
        let base = std::env::temp_dir().join(format!("cb_comfy_wf_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let storage = AppStorage::from_root(base.clone());
        let make_wf = |id: &str, name: &str| ComfyWorkflowItem {
            id: id.to_string(),
            name: name.to_string(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: serde_json::json!({
                "1": { "class_type": "LoadImage", "inputs": { "image": "a.png" } }
            }),
            mapping: Default::default(),
        };

        let created = storage
            .upsert_comfy_workflow(make_wf("wf_a", "  Flux 修图  "))
            .unwrap();
        assert_eq!(created.len(), 5);
        assert_eq!(created[0].name, "Flux 修图");

        // 同一工作流 ID 使用同名更新应成功
        let updated = storage
            .upsert_comfy_workflow(make_wf("wf_a", "Flux 修图"))
            .unwrap();
        assert_eq!(updated.len(), 5);
        assert_eq!(updated[0].id, "wf_a");

        // 不同 ID 使用同名（忽略大小写）应被拒绝
        let err = storage
            .upsert_comfy_workflow(make_wf("wf_b", "flux 修图"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("已存在同名工作流"), "got error: {}", err);
        assert_eq!(storage.load_comfy_workflows().len(), 5);

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn comfy_workflow_seed_is_persisted_once_and_deleted_items_stay_deleted() {
        let base =
            std::env::temp_dir().join(format!("cb_comfy_seed_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let storage = AppStorage::from_root(base.clone());

        let first_read = storage.load_comfy_workflows();
        assert_eq!(first_read.len(), 4);
        assert_eq!(first_read[0].id, "builtin-flux2-klein-edit");
        assert_eq!(first_read[1].id, "builtin-flux2-klein-txt2img");
        assert!(storage.comfy_workflows_path().is_file());
        let removed_id = first_read[0].id.clone();

        let after_delete = storage.delete_comfy_workflow(&removed_id).unwrap();
        assert_eq!(after_delete.len(), first_read.len() - 1);
        let second_read = storage.load_comfy_workflows();
        assert_eq!(second_read.len(), first_read.len() - 1);
        assert!(!second_read.iter().any(|workflow| workflow.id == removed_id));
        storage.save_comfy_workflows(&[]).unwrap();
        assert!(storage.load_comfy_workflows().is_empty());

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn old_comfy_workflow_mapping_is_backfilled_without_replacing_custom_mappings() {
        let base =
            std::env::temp_dir().join(format!("cb_comfy_migrate_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let storage = AppStorage::from_root(base.clone());
        let prompt_ref = crate::models::ComfyNodeFieldRef {
            node_id: "3".into(),
            field: "text".into(),
        };
        let image_ref = crate::models::ComfyNodeFieldRef {
            node_id: "99".into(),
            field: "image".into(),
        };
        let steps_ref = crate::models::ComfyNodeFieldRef {
            node_id: "99".into(),
            field: "manual_steps".into(),
        };
        let workflow = ComfyWorkflowItem {
            id: "old_workflow".into(),
            name: "Old workflow".into(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: serde_json::from_str(include_str!(
                "../../workflows/flux2-klein-4b-edit-starter.api.json"
            ))
            .unwrap(),
            mapping: crate::models::ComfyWorkflowMapping {
                positive_prompt: Some(prompt_ref.clone()),
                input_image: Some(image_ref.clone()),
                steps: Some(steps_ref.clone()),
                ..Default::default()
            },
        };
        let mut old_json = serde_json::to_value(vec![workflow]).unwrap();
        let old_mapping = old_json[0]["mapping"].as_object_mut().unwrap();
        old_mapping.remove("primaryModel");
        old_mapping.remove("primaryModelType");
        old_mapping.remove("modelLoaders");
        old_mapping.remove("supportsMultiReference");
        fs::write(
            storage.comfy_workflows_path(),
            serde_json::to_vec_pretty(&old_json).unwrap(),
        )
        .unwrap();

        let loaded = storage.load_comfy_workflows();
        assert_eq!(loaded.len(), 1);
        let mapping = &loaded[0].mapping;
        assert_eq!(mapping.primary_model_type.as_deref(), Some("unet"));
        assert_eq!(
            mapping
                .primary_model
                .as_ref()
                .map(|reference| reference.node_id.as_str()),
            Some("1")
        );
        assert_eq!(mapping.model_loaders.len(), 3);
        assert!(mapping.supports_multi_reference);
        assert_eq!(mapping.positive_prompt.as_ref(), Some(&prompt_ref));
        assert_eq!(mapping.input_image.as_ref(), Some(&image_ref));
        assert_eq!(mapping.steps.as_ref(), Some(&steps_ref));
        let persisted: serde_json::Value =
            serde_json::from_slice(&fs::read(storage.comfy_workflows_path()).unwrap()).unwrap();
        assert!(persisted[0]["mapping"]["primaryModel"].is_object());
        assert_eq!(
            persisted[0]["mapping"]["modelLoaders"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(persisted[0]["mapping"]["supportsMultiReference"], true);

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn test_store_cache_under_backup_and_archive() {
        let base = std::env::temp_dir().join(format!("cb_storage_test_{}", uuid::Uuid::new_v4()));
        let appdata = base.join("appdata");
        let backup = base.join("backup");
        fs::create_dir_all(&appdata).unwrap();
        let storage = AppStorage::from_root(appdata.clone());
        storage.set_backup_dir(backup.to_str().unwrap());
        let id = "gen_unit_test";
        let bytes = b"PNGDATA";
        let path = storage.save_png(id, bytes).unwrap();
        assert!(path.starts_with(backup.join(".cache")));
        assert!(!appdata.join("images").exists());
        assert_eq!(storage.read_png(id).unwrap(), bytes);

        // 重新加载索引后仍能读取
        let storage2 = AppStorage::from_root(appdata.clone());
        storage2.set_backup_dir(backup.to_str().unwrap());
        assert_eq!(storage2.read_png(id).unwrap(), bytes);

        let task = sample_task(id);
        let archive = storage2
            .backup_generated_image(backup.to_str().unwrap(), &task, id, false, false)
            .unwrap();
        let date = task_date_folder(&task.created_at);
        assert!(archive.starts_with(backup.join(&date).join("sample")));
        assert_eq!(
            archive.file_name().and_then(|s| s.to_str()),
            Some("001_test-model_1K.png")
        );
        // 默认不保存选区裁剪图
        assert!(!archive
            .parent()
            .unwrap()
            .join("001_test-model_1K_选区.png")
            .exists());
        assert!(!backup.join(".cache").join(format!("{}.png", id)).exists());
        assert_eq!(storage2.read_png(id).unwrap(), bytes);
        let record = archive.parent().unwrap().join(format!("{}.json", task.id));
        assert!(record.is_file());

        // 同一张图再次调用备份保持幂等，不重复新增序号
        let archive_again = storage2
            .backup_generated_image(backup.to_str().unwrap(), &task, id, false, false)
            .unwrap();
        assert_eq!(archive_again, archive);

        // 第二张图开启 save_selection_crop：自动递增为 002_<模型名>_2K.png 并配对保存 002_<模型名>_2K_选区.png
        let cap2 = "cap_sel_crop_2";
        storage2.save_png(cap2, b"CROP2").unwrap();
        let id2 = "gen_unit_test_2";
        storage2.save_png(id2, b"PNGDATA2").unwrap();
        let mut task2 = sample_task(id2);
        task2.id = "task_unit_test_2".to_string();
        task2.capture_id = Some(cap2.to_string());
        task2.resolution_tier = "2K".to_string();
        task2.model = "rhart-image-n-pro-official/edit".to_string();
        task2.results[0].model = "rhart-image-n-pro-official/edit".to_string();
        let archive2 = storage2
            .backup_generated_image(backup.to_str().unwrap(), &task2, id2, false, true)
            .unwrap();
        assert_eq!(
            archive2.file_name().and_then(|s| s.to_str()),
            Some("002_全能图片PRO-图生图_2K.png")
        );
        let crop2 = archive2
            .parent()
            .unwrap()
            .join("002_全能图片PRO-图生图_2K_选区.png");
        assert_eq!(fs::read(&crop2).unwrap(), b"CROP2");

        // 清理历史缓存时，已归档到日期目录的文件保留
        storage2.remove_image(id);
        assert!(archive.is_file());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_cleanup_expired_backups_respects_favorites() {
        let base = std::env::temp_dir().join(format!("cb_cleanup_test_{}", uuid::Uuid::new_v4()));
        let appdata = base.join("appdata");
        let backup = base.join("backup");
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(backup.join(".cache")).unwrap();
        fs::create_dir_all(backup.join("not-a-date")).unwrap();
        fs::create_dir_all(backup.join("2025-01-01").join("old_normal")).unwrap();
        fs::create_dir_all(backup.join("2025-01-02").join("old_fav")).unwrap();
        fs::create_dir_all(backup.join("2025-01-02").join("old_other")).unwrap();
        fs::create_dir_all(backup.join("2026-12-27").join("recent")).unwrap();

        fs::write(backup.join(".cache").join("cap_x.png"), b"CACHE").unwrap();
        fs::write(backup.join("not-a-date").join("keep.txt"), b"KEEP").unwrap();
        fs::write(
            backup
                .join("2025-01-01")
                .join("old_normal")
                .join("001_a_1K.png"),
            b"OLD1",
        )
        .unwrap();
        fs::write(
            backup
                .join("2025-01-02")
                .join("old_fav")
                .join("001_b_2K.png"),
            b"FAV1",
        )
        .unwrap();
        fs::write(
            backup
                .join("2025-01-02")
                .join("old_other")
                .join("001_c_2K.png"),
            b"OLD2",
        )
        .unwrap();
        fs::write(
            backup
                .join("2026-12-27")
                .join("recent")
                .join("001_d_4K.png"),
            b"NEW1",
        )
        .unwrap();

        let storage = AppStorage::from_root(appdata);
        storage.set_backup_dir(backup.to_str().unwrap());

        let mut fav_task = sample_task("gen_fav");
        fav_task.created_at = "2025-01-02T08:00:00+08:00".to_string();
        fav_task.source_name = Some("old_fav.png".to_string());
        fav_task.favorite = true;

        let cutoff = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        let res = storage
            .cleanup_expired_backups_before(&backup, cutoff, &[fav_task])
            .unwrap();

        assert_eq!(res.removed_folders, 2); // 2025-01-01 + 2025-01-02/old_other
        assert_eq!(res.removed_files, 2);
        assert_eq!(res.skipped_favorite_folders, 1);
        assert!(!backup.join("2025-01-01").exists());
        assert!(!backup.join("2025-01-02").join("old_other").exists());
        assert!(backup
            .join("2025-01-02")
            .join("old_fav")
            .join("001_b_2K.png")
            .is_file());
        assert!(backup
            .join("2026-12-27")
            .join("recent")
            .join("001_d_4K.png")
            .is_file());
        assert!(backup.join(".cache").join("cap_x.png").is_file());
        assert!(backup.join("not-a-date").join("keep.txt").is_file());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_migrate_legacy_images_into_backup() {
        let base = std::env::temp_dir().join(format!("cb_migrate_test_{}", uuid::Uuid::new_v4()));
        let appdata = base.join("appdata");
        let backup = base.join("backup");
        let legacy = appdata.join("images");
        fs::create_dir_all(&legacy).unwrap();
        let cap_id = "cap_legacy";
        let gen_id = "gen_legacy";
        fs::write(legacy.join(format!("{}.png", cap_id)), b"CAP").unwrap();
        fs::write(legacy.join(format!("{}.png", gen_id)), b"GEN").unwrap();
        fs::write(legacy.join("gen_orphan.png"), b"ORPHAN").unwrap();

        let mut task = sample_task(gen_id);
        task.capture_id = Some(cap_id.to_string());

        let storage = AppStorage::from_root(appdata.clone());
        storage.set_backup_dir(backup.to_str().unwrap());
        storage.migrate_legacy_images(&[task.clone()], backup.to_str().unwrap());

        assert!(!legacy.join(format!("{}.png", cap_id)).exists());
        assert!(!legacy.join(format!("{}.png", gen_id)).exists());
        assert!(!legacy.join("gen_orphan.png").exists());

        let cap_path = backup.join(".cache").join(format!("{}.png", cap_id));
        assert_eq!(fs::read(&cap_path).unwrap(), b"CAP");
        let date = task_date_folder(&task.created_at);
        let gen_path = backup
            .join(date)
            .join("sample")
            .join(format!("{}.png", gen_id));
        assert_eq!(fs::read(&gen_path).unwrap(), b"GEN");
        assert_eq!(storage.read_png(cap_id).unwrap(), b"CAP");
        assert_eq!(storage.read_png(gen_id).unwrap(), b"GEN");

        storage.remove_image(cap_id);
        assert!(!cap_path.exists());
        storage.remove_image(gen_id);
        assert!(gen_path.is_file());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_settings_dpapi_and_export_import() {
        let base = std::env::temp_dir().join(format!("cb_secret_test_{}", uuid::Uuid::new_v4()));
        let appdata = base.join("appdata");
        fs::create_dir_all(&appdata).unwrap();
        let storage = AppStorage::from_root(appdata.clone());

        let mut settings = AppSettings::default();
        settings.profiles.push(ProviderProfile {
            id: "profile-my-relay".to_string(),
            name: "我的中转".to_string(),
            protocol: crate::models::ProviderProtocol::OpenAiCompat,
            preset_tag: "custom".to_string(),
            base_url: "https://tokeness.ai/v1".to_string(),
            website_url: "https://tokeness.ai".to_string(),
            api_key: "sk-secret-demo-123456".to_string(),
            default_model: "gemini-nano-banana-pro".to_string(),
            image_models: vec!["gemini-nano-banana-pro".to_string()],
            all_models: vec!["gemini-nano-banana-pro".to_string()],
            custom_models: vec![],
            enabled_image_models: vec![],
            enabled_text_models: vec![],
            auth_code: String::new(),
            polish_model: String::new(),
            supports_image: true,
            supports_text: true,
        });
        settings.active_profile_id = "profile-my-relay".to_string();
        settings.active_polish_profile_id = "profile-my-relay".to_string();
        storage.save_settings(&settings).unwrap();

        let disk_raw = fs::read_to_string(appdata.join("settings.json")).unwrap();
        #[cfg(windows)]
        {
            assert!(!disk_raw.contains("sk-secret-demo-123456"));
            assert!(disk_raw.contains("dpapi:"));
        }

        let loaded = storage.load_settings();
        assert_eq!(loaded.profiles.len(), 1);
        assert_eq!(loaded.profiles[0].api_key, "sk-secret-demo-123456");

        // 导出便携 API 配置文件
        let export_path = base.join("api-export.json");
        let count = storage.export_api_config(&loaded, &export_path).unwrap();
        assert_eq!(count, loaded.profiles.len());
        let export_raw = fs::read_to_string(&export_path).unwrap();
        assert!(export_raw.contains("sk-secret-demo-123456"));

        // 在另一份干净配置上导入并合并
        let fresh_dir = base.join("fresh");
        fs::create_dir_all(&fresh_dir).unwrap();
        let storage2 = AppStorage::from_root(fresh_dir.clone());
        let fresh_defaults = AppSettings::default();
        let res = storage2
            .import_api_config(&fresh_defaults, &export_path)
            .unwrap();
        assert_eq!(res.settings.profiles[0].api_key, "sk-secret-demo-123456");
        assert_eq!(res.settings.profiles[0].name, "我的中转");
        assert_eq!(res.added_count, 1);

        // 导入后新电脑本地 settings.json 自动 DPAPI 加密
        let disk_raw2 = fs::read_to_string(fresh_dir.join("settings.json")).unwrap();
        #[cfg(windows)]
        assert!(!disk_raw2.contains("sk-secret-demo-123456"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_migrate_backup_dir_rewrites_index() {
        let base = std::env::temp_dir().join(format!("cb_move_bak_{}", uuid::Uuid::new_v4()));
        let appdata = base.join("AppData");
        let old_pic = base.join("OldPictures");
        let new_img = base.join("Images");
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(old_pic.join(".cache")).unwrap();
        fs::create_dir_all(old_pic.join("2026-12-25").join("demo")).unwrap();
        let old_cap = old_pic.join(".cache").join("cap_1.png");
        let old_gen = old_pic.join("2026-12-25").join("demo").join("gen_1.png");
        fs::write(&old_cap, b"CAP1").unwrap();
        fs::write(&old_gen, b"GEN1").unwrap();

        let storage = AppStorage::from_root(appdata);
        storage.set_backup_dir(old_pic.to_str().unwrap());
        storage.register_path("cap_1", &old_cap);
        storage.register_path("gen_1", &old_gen);

        let moved = storage.migrate_backup_dir_from_to(&old_pic, &new_img);
        assert_eq!(moved, 2);
        storage.set_backup_dir(new_img.to_str().unwrap());
        assert!(new_img.join(".cache").join("cap_1.png").is_file());
        assert!(new_img
            .join("2026-12-25")
            .join("demo")
            .join("gen_1.png")
            .is_file());
        assert_eq!(storage.read_png("cap_1").unwrap(), b"CAP1");
        assert_eq!(storage.read_png("gen_1").unwrap(), b"GEN1");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_seed_upgrade_backfills_website_and_runninghub() {
        let base = std::env::temp_dir().join(format!("cb_seed_test_{}", uuid::Uuid::new_v4()));
        let appdata = base.join("appdata");
        fs::create_dir_all(&appdata).unwrap();
        let storage = AppStorage::from_root(appdata.clone());

        // 模拟旧版本配置：包含多个未配置空内置种子 + 已配置的 Tokeness / 蚂蚁数科 / 方舟 / RunningHub
        let mut legacy_profiles = builtin_domestic_profiles();
        legacy_profiles.insert(
            0,
            ProviderProfile {
                id: "profile-custom-openai".to_string(),
                name: "Maas蚂蚁数科".to_string(),
                protocol: crate::models::ProviderProtocol::OpenAiCompat,
                preset_tag: "custom".to_string(),
                base_url: "https://maas-api.antdigital.com/v1".to_string(),
                website_url: String::new(),
                api_key: "sk-ant-keep".to_string(),
                default_model: String::new(),
                image_models: vec![],
                all_models: vec![],
                custom_models: vec![],
                enabled_image_models: vec![],
                enabled_text_models: vec![],
                auth_code: String::new(),
                polish_model: String::new(),
                supports_image: true,
                supports_text: true,
            },
        );
        legacy_profiles.push(ProviderProfile {
            id: "profile-tokeness".to_string(),
            name: "Tokeness".to_string(),
            protocol: crate::models::ProviderProtocol::OpenAiCompat,
            preset_tag: "custom".to_string(),
            base_url: "https://n.tokeness.dev/v1".to_string(),
            website_url: String::new(),
            api_key: "sk-tk-keep".to_string(),
            default_model: String::new(),
            image_models: vec![],
            all_models: vec![],
            custom_models: vec![],
            enabled_image_models: vec![],
            enabled_text_models: vec![],
            auth_code: String::new(),
            polish_model: String::new(),
            supports_image: true,
            supports_text: true,
        });
        for p in &mut legacy_profiles {
            p.website_url.clear();
        }
        // 用户自定义过的官网链接不应被覆盖
        if let Some(ark) = legacy_profiles.iter_mut().find(|p| p.preset_tag == "ark") {
            ark.website_url = "https://custom.ark.local".to_string();
            ark.api_key = "sk-ark-keep".to_string();
        }
        if let Some(rh) = legacy_profiles
            .iter_mut()
            .find(|p| p.id == "profile-runninghub")
        {
            rh.api_key = "rh-key-keep".to_string();
        }

        let old = AppSettings {
            builtin_seed_version: 2,
            profiles: legacy_profiles,
            active_profile_id: "profile-tokeness".to_string(),
            active_polish_profile_id: "profile-custom-openai".to_string(),
            ..Default::default()
        };
        storage.save_settings(&old).unwrap();

        let upgraded = storage.load_settings();
        assert_eq!(upgraded.builtin_seed_version, BUILTIN_SEED_VERSION);
        // 仅保留 4 个已配置实例，未配置空内置种子已自动清理迁入模板库
        assert_eq!(upgraded.profiles.len(), 4);
        assert!(upgraded
            .profiles
            .iter()
            .any(|p| p.id == "profile-runninghub"
                && p.website_url == "https://www.runninghub.cn/console"));
        assert!(upgraded
            .profiles
            .iter()
            .any(|p| p.id == "profile-tokeness" && p.website_url == "https://tokeness.ai"));
        assert!(upgraded
            .profiles
            .iter()
            .any(|p| p.id == "profile-custom-openai"
                && p.website_url == "https://maas.antdigital.com/"));
        let ark = upgraded
            .profiles
            .iter()
            .find(|p| p.preset_tag == "ark")
            .unwrap();
        assert_eq!(ark.website_url, "https://custom.ark.local");
        assert_eq!(ark.api_key, "sk-ark-keep");

        // 测试 import_api_config 合并新增字段（website_url / custom_models / enabled_* / auth_code）
        let export_path = base.join("merge-export.json");
        let mut exported = upgraded.clone();
        if let Some(rh) = exported
            .profiles
            .iter_mut()
            .find(|p| p.id == "profile-runninghub")
        {
            rh.api_key = "rh-key-123".to_string();
            rh.auth_code = "1877265245566922753:3:9".to_string();
            rh.custom_models = vec!["my-custom-rh".to_string()];
            rh.enabled_image_models = vec!["rhart-image-n-pro-official".to_string()];
        }
        storage.export_api_config(&exported, &export_path).unwrap();

        let mut local = upgraded.clone();
        if let Some(rh) = local
            .profiles
            .iter_mut()
            .find(|p| p.id == "profile-runninghub")
        {
            rh.custom_models = vec!["local-only-rh".to_string()];
        }
        let imported = storage.import_api_config(&local, &export_path).unwrap();
        let rh = imported
            .settings
            .profiles
            .iter()
            .find(|p| p.id == "profile-runninghub")
            .unwrap();
        assert_eq!(rh.api_key, "rh-key-123");
        assert_eq!(rh.auth_code, "1877265245566922753:3:9");
        assert_eq!(rh.website_url, "https://www.runninghub.cn/console");
        assert_eq!(
            rh.custom_models,
            vec!["my-custom-rh".to_string(), "local-only-rh".to_string()]
        );
        assert_eq!(
            rh.enabled_image_models,
            vec!["rhart-image-n-pro-official".to_string()]
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_fast_png_protocol_thumb_cache_and_zero_reencode() {
        let base = std::env::temp_dir().join(format!("cb_fast_proto_{}", uuid::Uuid::new_v4()));
        let appdata = base.join("appdata");
        let backup = base.join("backup");
        fs::create_dir_all(&appdata).unwrap();
        let storage = AppStorage::from_root(appdata.clone());
        storage.set_backup_dir(backup.to_str().unwrap());

        // 1. 生成 1216x832 测试 RGBA 像素并用高速 PNG 编码器编码
        let (w, h) = (1216u32, 832u32);
        let mut raw = vec![0u8; (w * h * 4) as usize];
        for (i, px) in raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px[0] = (i % 251) as u8;
            px[1] = ((i / 13) % 239) as u8;
            px[2] = ((i / 97) % 227) as u8;
            px[3] = 255;
        }
        let t0 = std::time::Instant::now();
        let png = AppStorage::encode_pixels_fast_png(w, h, 4, &raw).unwrap();
        let enc_ms = t0.elapsed().as_millis();
        assert!(!png.is_empty());

        // 2. 验证零重编码透传（原始字节完全一致，且解析 IHDR 仅需微秒级）
        let t1 = std::time::Instant::now();
        let norm = crate::providers::normalize_to_png(png.clone()).unwrap();
        let norm_us = t1.elapsed().as_micros();
        assert_eq!(norm.width, w);
        assert_eq!(norm.height, h);
        assert_eq!(norm.png_bytes, png);

        // 3. 验证 cbimg 协议原图直出与缩略图磁盘缓存
        storage.save_png("gen_fast_1", &png).unwrap();
        let (orig_bytes, orig_mime) = storage.read_image_for_protocol("gen_fast_1", None).unwrap();
        assert_eq!(orig_mime, "image/png");
        assert_eq!(orig_bytes.len(), png.len());

        let (thumb1, thumb1_mime) = storage
            .read_image_for_protocol("gen_fast_1", Some(360))
            .unwrap();
        assert_eq!(thumb1_mime, "image/jpeg");
        assert!(thumb1.len() < png.len() / 4);
        assert!(backup
            .join(".cache")
            .join("thumbs")
            .join("gen_fast_1_w360.jpg")
            .is_file());

        // 第二次命中磁盘缓存
        let t2 = std::time::Instant::now();
        let (thumb2, _) = storage
            .read_image_for_protocol("gen_fast_1", Some(360))
            .unwrap();
        let cache_hit_us = t2.elapsed().as_micros();
        assert_eq!(thumb1, thumb2);

        // 4. 验证 history.json 不再内联 Base64，仅存轻量 cbimg URL
        let mut task = sample_task("gen_fast_1");
        task.results[0].preview_data_url = AppStorage::make_preview_data_url(&png);
        storage.save_history(&[task]).unwrap();
        let hist_raw = fs::read_to_string(appdata.join("history.json")).unwrap();
        assert!(!hist_raw.contains("data:image/png;base64,"));
        assert!(hist_raw.contains("cbimg"));

        eprintln!(
            "[BENCH] 1216x832 fast_png={}ms | zero_reencode_ihdr={}us | thumb_cache_hit={}us | hist_bytes={}",
            enc_ms,
            norm_us,
            cache_hit_us,
            hist_raw.len()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_mask_gray8_helpers() {
        let base = std::env::temp_dir().join(format!("cb_mask_test_{}", uuid::Uuid::new_v4()));
        let storage = AppStorage::from_root(base.clone());
        let gray = vec![0u8, 255, 128, 64];

        let png = AppStorage::encode_gray8_fast_png(2, 2, &gray).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_luma8();
        assert_eq!(decoded.as_raw(), &gray);
        assert!(AppStorage::encode_gray8_fast_png(2, 2, &[0u8; 3]).is_err());
        assert!(AppStorage::encode_gray8_fast_png(0, 2, &gray).is_err());

        storage.save_png("mask_unit_test", &png).unwrap();
        let (orig_w, orig_h, bytes) = storage
            .read_mask_as_gray8_resized("mask_unit_test", 2, 2)
            .unwrap();
        assert_eq!((orig_w, orig_h), (2, 2));
        assert_eq!(bytes, gray);
        let (orig_w, orig_h, resized_bytes) = storage
            .read_mask_as_gray8_resized("mask_unit_test", 4, 4)
            .unwrap();
        assert_eq!((orig_w, orig_h), (2, 2));
        assert_eq!(resized_bytes.len(), 16);
        // 目标尺寸按 1~16384 夹取
        let (_, _, clamped_bytes) = storage
            .read_mask_as_gray8_resized("mask_unit_test", 0, 0)
            .unwrap();
        assert_eq!(clamped_bytes.len(), 1);

        let all_white = AppStorage::encode_gray8_fast_png(2, 2, &[255u8; 4]).unwrap();
        let all_black = AppStorage::encode_gray8_fast_png(2, 2, &[0u8; 4]).unwrap();
        assert!(!AppStorage::mask_has_transparency(&all_white));
        assert!(!AppStorage::mask_has_transparency(&all_black));
        assert!(AppStorage::mask_has_transparency(&png));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_mask_settings_defaults_and_clamping() {
        let base = std::env::temp_dir().join(format!("cb_mask_settings_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let storage = AppStorage::from_root(base.clone());
        let mut value = serde_json::to_value(AppSettings::default()).unwrap();

        // 旧配置缺少新增字段时应回退到默认值 0 / true / 8
        let obj = value.as_object_mut().unwrap();
        obj.remove("contextPaddingPct");
        obj.remove("autoApplySelectionMask");
        obj.remove("maskFeatherPx");
        atomic_write(
            &storage.settings_path(),
            serde_json::to_string(&value).unwrap().as_bytes(),
        )
        .unwrap();
        let loaded = storage.load_settings();
        assert_eq!(loaded.context_padding_pct, 0);
        assert!(loaded.auto_apply_selection_mask);
        assert_eq!(loaded.mask_feather_px, 8);

        // 超范围值应在加载时夹取到 0..=60 / 0..=64
        let obj = value.as_object_mut().unwrap();
        obj.insert("contextPaddingPct".to_string(), serde_json::json!(99));
        obj.insert("maskFeatherPx".to_string(), serde_json::json!(999));
        atomic_write(
            &storage.settings_path(),
            serde_json::to_string(&value).unwrap().as_bytes(),
        )
        .unwrap();
        let clamped = storage.load_settings();
        assert_eq!(clamped.context_padding_pct, 60);
        assert_eq!(clamped.mask_feather_px, 64);

        let _ = fs::remove_dir_all(&base);
    }
}
