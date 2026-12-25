use std::fs;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use chrono::{DateTime, Local};

use crate::models::{
    builtin_domestic_profiles, default_backup_dir, AppSettings, CapturedImage, GenerationTask,
    PromptHistoryItem, PromptPreset, BUILTIN_SEED_VERSION,
};

const HISTORY_LIMIT: usize = 80;
const PROMPT_HISTORY_LIMIT: usize = 50;
const DATA_POINTER_NAME: &str = "canvas-bridge-ps.data-dir";
const DATA_FILES: [&str; 5] = [
    "settings.json",
    "history.json",
    "presets.json",
    "prompt_history.json",
    "image_index.json",
];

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
        a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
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

fn default_data_root() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("CanvasBridgePS")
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
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("CanvasBridgePS"));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("CanvasBridgePS"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("CanvasBridgePS-data"));
        }
    }
    candidates.push(std::env::temp_dir().join("CanvasBridgePS-data"));
    for cand in &candidates {
        if ensure_dir_writable(cand) {
            return cand.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("CanvasBridgePS"))
}

fn copy_missing_metadata(from: &Path, to: &Path) {
    for name in DATA_FILES {
        let src = from.join(name);
        let dst = to.join(name);
        if src.is_file() && !dst.exists() {
            let _ = fs::copy(&src, &dst);
        }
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
        let default_root = default_data_root();
        if !paths_equal(&base, &default_root) && !base.join("settings.json").exists() {
            copy_missing_metadata(&default_root, &base);
        }
        fs::create_dir_all(&base)
            .with_context(|| format!("Failed to create storage directory {:?}", base))?;
        Ok(Self::from_root(base))
    }

    fn from_root(root: PathBuf) -> Self {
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
        self.root.read().unwrap().clone()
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
        if !write_data_pointer(&new_root) {
            return Err(anyhow!("无法记录新的数据目录位置，请检查程序目录或用户目录写权限"));
        }
        *self.root.write().unwrap() = new_root.clone();
        Ok(new_root)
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
            let guard = self.image_index.read().unwrap();
            guard
                .iter()
                .map(|(k, v)| (k.clone(), v.to_string_lossy().to_string()))
                .collect()
        };
        let _ = fs::write(
            self.index_path(),
            serde_json::to_string_pretty(&map).unwrap_or_default(),
        );
    }

    pub fn set_backup_dir(&self, dir: &str) {
        let trimmed = dir.trim();
        let base = if trimmed.is_empty() {
            default_backup_dir()
        } else {
            trimmed.to_string()
        };
        *self.backup_root.write().unwrap() = Some(PathBuf::from(base));
    }

    fn backup_base(&self) -> Option<PathBuf> {
        self.backup_root.read().unwrap().clone()
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        self.backup_base().map(|b| b.join(".cache"))
    }

    fn register_path(&self, id: &str, path: &Path) {
        {
            self.image_index
                .write()
                .unwrap()
                .insert(id.to_string(), path.to_path_buf());
        }
        self.save_index();
    }

    fn lookup_path(&self, id: &str) -> Option<PathBuf> {
        self.image_index.read().unwrap().get(id).cloned()
    }

    fn forget_path(&self, id: &str) {
        let removed = self.image_index.write().unwrap().remove(id).is_some();
        if removed {
            self.save_index();
        }
    }

    fn forget_index_for_file(&self, path: &Path) {
        let changed = {
            let mut map = self.image_index.write().unwrap();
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

    pub fn load_settings(&self) -> AppSettings {
        let path = self.settings_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw) {
                if !parsed.profiles.is_empty() {
                    let ids: Vec<String> = parsed.profiles.iter().map(|p| p.id.clone()).collect();
                    if !ids.contains(&parsed.active_profile_id) {
                        parsed.active_profile_id = ids[0].clone();
                    }
                    // 兼容旧配置：未指定润饰供应商时回退到当前生图供应商
                    if parsed.active_polish_profile_id.is_empty()
                        || !ids.contains(&parsed.active_polish_profile_id)
                    {
                        parsed.active_polish_profile_id = parsed.active_profile_id.clone();
                    }
                    if parsed.backup_dir.trim().is_empty() {
                        parsed.backup_dir = default_backup_dir();
                    }
                    parsed.capture_upload_limit_mb = parsed.capture_upload_limit_mb.clamp(16, 2048);
                    parsed.capture_max_edge = parsed.capture_max_edge.clamp(256, 4096);
                    if parsed.builtin_seed_version < BUILTIN_SEED_VERSION {
                        for preset in builtin_domestic_profiles() {
                            if let Some(existing) = parsed.profiles.iter_mut().find(|p| p.id == preset.id) {
                                // 未配置 Key 的内置预设随版本更新示例模型；已配置的不动用户数据
                                if existing.api_key.trim().is_empty() {
                                    existing.base_url = preset.base_url;
                                    existing.protocol = preset.protocol;
                                    existing.preset_tag = preset.preset_tag;
                                    existing.default_model = preset.default_model;
                                    existing.image_models = preset.image_models;
                                    existing.all_models = preset.all_models;
                                    existing.polish_model = preset.polish_model;
                                    existing.supports_image = preset.supports_image;
                                    existing.supports_text = preset.supports_text;
                                }
                            } else {
                                parsed.profiles.push(preset);
                            }
                        }
                        parsed.builtin_seed_version = BUILTIN_SEED_VERSION;
                        let _ = self.save_settings(&parsed);
                    }
                    return parsed;
                }
            }
        }
        let defaults = AppSettings::default();
        let _ = self.save_settings(&defaults);
        defaults
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let json = serde_json::to_string_pretty(settings)?;
        fs::write(self.settings_path(), json)?;
        Ok(())
    }

    pub fn load_presets(&self) -> Vec<PromptPreset> {
        if let Ok(raw) = fs::read_to_string(self.presets_path()) {
            if let Ok(list) = serde_json::from_str::<Vec<PromptPreset>>(&raw) {
                return list;
            }
        }
        vec![
            PromptPreset {
                id: "preset-relight".to_string(),
                title: "自然融合补全".to_string(),
                prompt: "保持原图构图、光影方向与色彩氛围自然一致，高清摄影质感，边缘无接缝过渡".to_string(),
            },
            PromptPreset {
                id: "preset-studio".to_string(),
                title: "商业棚拍精修".to_string(),
                prompt: "高端商业产品摄影光影，柔和主光与轮廓高光，干净细节质感，8k 超清".to_string(),
            },
        ]
    }

    pub fn save_presets(&self, presets: &[PromptPreset]) -> Result<()> {
        let json = serde_json::to_string_pretty(presets)?;
        fs::write(self.presets_path(), json)?;
        Ok(())
    }

    pub fn load_history(&self) -> Vec<GenerationTask> {
        if let Ok(raw) = fs::read_to_string(self.history_path()) {
            if let Ok(mut list) = serde_json::from_str::<Vec<GenerationTask>>(&raw) {
                // Rehydrate small previews if missing or keep up to HISTORY_LIMIT items
                list.truncate(HISTORY_LIMIT);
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
        let json = serde_json::to_string_pretty(&items.iter().take(PROMPT_HISTORY_LIMIT).collect::<Vec<_>>())?;
        fs::write(self.prompt_history_path(), json)?;
        Ok(())
    }

    pub fn save_history(&self, tasks: &[GenerationTask]) -> Result<()> {
        // 持久化时把 previewDataUrl 换成缩略图，避免 history.json 被整张 PNG 的 base64 撑爆
        let mut items = Vec::new();
        for task in tasks.iter().take(HISTORY_LIMIT) {
            let mut value = serde_json::to_value(task)?;
            if let Some(results) = value.get_mut("results").and_then(|r| r.as_array_mut()) {
                for img in results.iter_mut() {
                    let thumb = img
                        .get("thumbDataUrl")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if let Some(obj) = img.as_object_mut() {
                        obj.remove("thumbDataUrl");
                        if !thumb.is_empty() {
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
        let json = serde_json::to_string_pretty(&items)?;
        fs::write(self.history_path(), json)?;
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
            let bytes = fs::read(&legacy).with_context(|| format!("Image not found: {:?}", legacy))?;
            self.register_path(id, &legacy);
            return Ok(bytes);
        }
        if let Some(root) = self.backup_base() {
            let filename = format!("{}.png", safe);
            let mut visited = 0usize;
            if let Some(found) = find_file_in_tree(&root, &filename, 4, &mut visited) {
                let bytes = fs::read(&found).with_context(|| format!("Image not found: {:?}", found))?;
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
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !keep.contains(stem) && fs::remove_file(&path).is_ok() {
                    removed_paths.push(path);
                }
            }
        }
        if !removed_paths.is_empty() {
            {
                let mut map = self.image_index.write().unwrap();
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
                result_targets.entry(img.id.clone()).or_insert_with(|| {
                    dir.join(format!("{}.png", sanitize_image_id(&img.id)))
                });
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

    /// 备份完整的 P 图原图到 <root>/<日期>/<原图名>/original.png
    pub fn backup_capture_image(&self, backup_dir: &str, captured: &CapturedImage) -> Result<PathBuf> {
        let date = Local::now().format("%Y-%m-%d").to_string();
        let dir = self.backup_folder(backup_dir, &date, &captured.doc_title)?;
        let bytes = self.read_png(&captured.id)?;
        let file = dir.join("original.png");
        fs::write(&file, bytes)?;
        // 清掉旧版本按选区裁图备份的 original_<id>.png
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if name != "original.png" && name.starts_with("original_") && name.ends_with(".png") {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        Ok(file)
    }

    /// 备份 AI 生成图并写入/更新对应任务的 JSON 记录
    pub fn backup_generated_image(
        &self,
        backup_dir: &str,
        task: &GenerationTask,
        image_id: &str,
        prune_older: bool,
    ) -> Result<PathBuf> {
        let source = task.source_name.as_deref().unwrap_or("文生图");
        let date = task_date_folder(&task.created_at);
        let dir = self.backup_folder(backup_dir, &date, source)?;
        let safe_image = sanitize_image_id(image_id);
        let file = dir.join(format!("{}.png", safe_image));
        // 图片本体已经在备份目录的 .cache 中，这里直接移动到 日期/原图名 归档目录，不再复制
        self.relocate_image_to(image_id, &file)?;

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
        let files: Vec<String> = images
            .iter()
            .filter_map(|v| v.as_str())
            .map(|id| format!("{}.png", sanitize_component(id)))
            .collect();
        let prev_placed = doc
            .get("placed")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let record = serde_json::json!({
            "taskId": task.id,
            "sourceName": source,
            "provider": task.profile_name,
            "model": task.model,
            "prompt": task.prompt,
            "createdAt": task.created_at,
            "placed": prev_placed || task.placed,
            "bounds": task.capture_bounds,
            "images": images,
            "files": files,
            "items": task
                .results
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "id": r.id,
                        "model": r.model,
                        "provider": r.provider_name,
                    })
                })
                .collect::<Vec<_>>(),
        });
        fs::write(
            &record_path,
            serde_json::to_string_pretty(&record).unwrap_or_default(),
        )?;

        if prune_older {
            let mut keep_files: std::collections::HashSet<String> = task
                .results
                .iter()
                .map(|r| format!("{}.png", sanitize_component(&r.id)))
                .collect();
            keep_files.insert(format!("{}.png", safe_image));
            for id in images.iter().filter_map(|v| v.as_str()) {
                keep_files.insert(format!("{}.png", sanitize_component(id)));
            }
            let current_record = format!("{}.json", sanitize_component(&task.id));
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if name == current_record {
                        continue;
                    }
                    if name.starts_with("task_") && name.ends_with(".json") {
                        let _ = fs::remove_file(&path);
                    } else if name.starts_with("gen_")
                        && name.ends_with(".png")
                        && !keep_files.contains(name)
                    {
                        if fs::remove_file(&path).is_ok() {
                            self.forget_index_for_file(&path);
                        }
                    }
                }
            }
        }
        Ok(file)
    }

    pub fn make_preview_data_url(png_bytes: &[u8]) -> String {
        let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
        format!("data:image/png;base64,{}", b64)
    }

    /// 生成小尺寸 JPEG 缩略图，用于历史记录持久化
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
            source_name: Some("sample.jpg".to_string()),
            fit_mode: "selection".to_string(),
            placed: false,
            duration_ms: None,
        }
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
            .backup_generated_image(backup.to_str().unwrap(), &task, id, false)
            .unwrap();
        let date = task_date_folder(&task.created_at);
        assert!(archive.starts_with(backup.join(date).join("sample")));
        assert!(!backup.join(".cache").join(format!("{}.png", id)).exists());
        assert_eq!(storage2.read_png(id).unwrap(), bytes);
        let record = archive.parent().unwrap().join(format!("{}.json", task.id));
        assert!(record.is_file());

        // 清理历史缓存时，已归档到日期目录的文件保留
        storage2.remove_image(id);
        assert!(archive.is_file());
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
}
