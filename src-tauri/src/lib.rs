mod bridge;
mod logger;
mod models;
mod net_proxy;
mod plugin_install;
mod providers;
mod ps_launcher;
mod storage;
mod updater;
mod win32_dock;

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::Utc;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::bridge::PsBridgeHub;
use crate::models::{
    ApiConfigImportResult, AppSettings, BackupCleanupResult, BridgeStatus, CapturedImage,
    ComfyModelCatalog, ComfyWorkflowInspectResult, ComfyWorkflowItem, DockMode, FetchModelsResult,
    GenerateRequest, GeneratedImage, GenerationSlot, GenerationTask, LaunchPsResult,
    PhotoshopInstallation, PromptHistoryItem, PromptPreset, ProviderBalance, ProviderProfile,
    ProviderProtocol, SdWebUiResources, SelectionBounds, TaskStatus,
};
use crate::storage::AppStorage;

const MAX_WORKFLOW_FILE_BYTES: usize = 32 * 1024 * 1024;

struct ComfyTaskRuns {
    cancel_flag: Arc<AtomicBool>,
    runs: Vec<(String, String, String)>,
}

#[derive(Default)]
struct ComfyRunTracker {
    tasks: HashMap<String, ComfyTaskRuns>,
}

impl ComfyRunTracker {
    fn register_task(&mut self, task_id: &str) -> Arc<AtomicBool> {
        let entry = self
            .tasks
            .entry(task_id.to_string())
            .or_insert_with(|| ComfyTaskRuns {
                cancel_flag: Arc::new(AtomicBool::new(false)),
                runs: Vec::new(),
            });
        entry.cancel_flag.clone()
    }

    /// 同步注册已提交到 ComfyUI 的 prompt；若任务已被取消或条目已移除则返回 true 让调用方立即中断
    fn register_run(&mut self, task_id: &str, run: (String, String, String)) -> bool {
        let Some(entry) = self.tasks.get_mut(task_id) else {
            return true;
        };
        if entry.cancel_flag.load(Ordering::Acquire) {
            return true;
        }
        entry.runs.push(run);
        false
    }

    fn cancel_task(&mut self, task_id: &str) -> Vec<(String, String, String)> {
        if let Some(entry) = self.tasks.remove(task_id) {
            entry.cancel_flag.store(true, Ordering::Release);
            entry.runs
        } else {
            Vec::new()
        }
    }

    fn remove_task(&mut self, task_id: &str) {
        self.tasks.remove(task_id);
    }
}

struct SharedState {
    storage: AppStorage,
    bridge: PsBridgeHub,
    http_pool: net_proxy::DynamicHttpPool,
    settings: RwLock<AppSettings>,
    presets: RwLock<Vec<PromptPreset>>,
    prompt_history: Mutex<Vec<PromptHistoryItem>>,
    tasks: Mutex<Vec<GenerationTask>>,
    running_handles: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    comfy_runs: std::sync::Mutex<ComfyRunTracker>,
    backed_up_docs: Mutex<HashSet<String>>,
    ps_window_found: RwLock<bool>,
}

struct ComfyTaskCleanup {
    shared: Arc<SharedState>,
    task_id: String,
}

impl Drop for ComfyTaskCleanup {
    fn drop(&mut self) {
        self.shared
            .comfy_runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove_task(&self.task_id);
    }
}

async fn interrupt_comfy_runs(state: &Arc<SharedState>, runs: Vec<(String, String, String)>) {
    if runs.is_empty() {
        return;
    }
    let settings = state.settings.read().await.clone();
    let (proxy_client, _) = state.http_pool.client_for(&settings).await;
    for (base_url, api_key, prompt_id) in runs {
        let client = proxy_client.clone();
        tokio::spawn(async move {
            providers::interrupt_comfyui_run(&base_url, &api_key, &prompt_id, Some(client)).await;
        });
    }
}

/// 同步标记任务已取消并取走已登记 run，然后中止外层生成任务
async fn abort_task_and_take_comfy_runs(
    state: &Arc<SharedState>,
    task_id: &str,
) -> Vec<(String, String, String)> {
    let handle = state.running_handles.lock().await.remove(task_id);
    let runs = {
        let mut tracker = state.comfy_runs.lock().unwrap_or_else(|e| e.into_inner());
        tracker.cancel_task(task_id)
    };
    if let Some(handle) = handle {
        handle.abort();
        let _ = handle.await;
    }
    runs
}

#[tauri::command]
async fn get_settings(state: State<'_, Arc<SharedState>>) -> Result<AppSettings, String> {
    Ok(state.settings.read().await.clone())
}

fn capture_upload_limit_bytes(settings: &AppSettings) -> usize {
    settings.capture_upload_limit_mb.clamp(16, 2048) as usize * 1024 * 1024
}

#[tauri::command]
async fn save_settings(
    state: State<'_, Arc<SharedState>>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let mut settings = settings;
    settings.capture_upload_limit_mb = settings.capture_upload_limit_mb.clamp(16, 2048);
    settings.capture_max_edge = settings.capture_max_edge.clamp(256, 4096);
    settings.auto_cleanup_days = settings.auto_cleanup_days.clamp(1, 3650);
    settings.context_padding_pct = settings.context_padding_pct.clamp(0, 60);
    settings.mask_feather_px = settings.mask_feather_px.clamp(0, 64);
    settings.custom_uxp_dir = settings.custom_uxp_dir.trim().to_string();
    state
        .storage
        .save_settings(&settings)
        .map_err(|e| e.to_string())?;
    state.storage.set_backup_dir(&settings.backup_dir);
    state
        .bridge
        .set_max_upload_bytes(capture_upload_limit_bytes(&settings));
    *state.settings.write().await = settings.clone();
    Ok(settings)
}

#[tauri::command]
async fn export_api_config(
    state: State<'_, Arc<SharedState>>,
    path: String,
) -> Result<usize, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("请选择导出文件路径".to_string());
    }
    let settings = state.settings.read().await.clone();
    let count = state
        .storage
        .export_api_config(&settings, std::path::Path::new(trimmed))
        .map_err(|e| {
            logger::error("导出 API 配置失败", Some(&e.to_string()));
            e.to_string()
        })?;
    logger::ok(
        "已导出便携 API 配置",
        Some(&format!("{} 个供应商 · {}", count, trimmed)),
    );
    Ok(count)
}

#[tauri::command]
async fn import_api_config(
    state: State<'_, Arc<SharedState>>,
    path: String,
) -> Result<ApiConfigImportResult, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("请选择要导入的 API 配置文件".to_string());
    }
    let current = state.settings.read().await.clone();
    let res = state
        .storage
        .import_api_config(&current, std::path::Path::new(trimmed))
        .map_err(|e| {
            logger::error("导入 API 配置失败", Some(&e.to_string()));
            e.to_string()
        })?;
    *state.settings.write().await = res.settings.clone();
    logger::ok(
        "已导入 API 配置（本机自动加密保存）",
        Some(&format!(
            "文件内 {} 个 · 更新 {} · 新增 {} · {}",
            res.total_in_file, res.updated_count, res.added_count, trimmed
        )),
    );
    Ok(res)
}

#[tauri::command]
async fn get_presets(state: State<'_, Arc<SharedState>>) -> Result<Vec<PromptPreset>, String> {
    Ok(state.presets.read().await.clone())
}

#[tauri::command]
async fn reset_default_presets(
    state: State<'_, Arc<SharedState>>,
) -> Result<Vec<PromptPreset>, String> {
    let mut current = state.presets.read().await.clone();
    let defaults = AppStorage::default_presets();
    let mut merged = defaults.clone();
    for p in current.drain(..) {
        if !merged.iter().any(|d| d.id == p.id || d.title == p.title) {
            merged.push(p);
        }
    }
    state
        .storage
        .save_presets(&merged)
        .map_err(|e| e.to_string())?;
    *state.presets.write().await = merged.clone();
    Ok(merged)
}

#[tauri::command]
async fn save_presets(
    state: State<'_, Arc<SharedState>>,
    presets: Vec<PromptPreset>,
) -> Result<Vec<PromptPreset>, String> {
    state
        .storage
        .save_presets(&presets)
        .map_err(|e| e.to_string())?;
    *state.presets.write().await = presets.clone();
    Ok(presets)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AppDataInfo {
    data_dir: String,
    default_dir: String,
    is_default: bool,
}

fn app_data_info(state: &SharedState) -> AppDataInfo {
    let data_dir = state.storage.data_root();
    let default_dir = AppStorage::default_data_root();
    let is_default = data_dir
        .to_string_lossy()
        .eq_ignore_ascii_case(&default_dir.to_string_lossy());
    AppDataInfo {
        data_dir: data_dir.to_string_lossy().to_string(),
        default_dir: default_dir.to_string_lossy().to_string(),
        is_default,
    }
}

#[tauri::command]
async fn get_app_data_info(state: State<'_, Arc<SharedState>>) -> Result<AppDataInfo, String> {
    Ok(app_data_info(&state))
}

#[tauri::command]
async fn change_data_dir(
    state: State<'_, Arc<SharedState>>,
    path: String,
) -> Result<AppDataInfo, String> {
    state
        .storage
        .switch_data_root(&path)
        .map_err(|e| e.to_string())?;
    let settings = state.settings.read().await.clone();
    state
        .storage
        .save_settings(&settings)
        .map_err(|e| e.to_string())?;
    let presets = state.presets.read().await.clone();
    let _ = state.storage.save_presets(&presets);
    let prompt_history = state.prompt_history.lock().await.clone();
    let _ = state.storage.save_prompt_history(&prompt_history);
    let tasks = state.tasks.lock().await.clone();
    let _ = state.storage.save_history(&tasks);
    let new_root = state.storage.data_root();
    logger::set_dir(new_root.join("logs"));
    logger::ok("软件数据目录已切换", Some(&new_root.to_string_lossy()));
    Ok(app_data_info(&state))
}

#[tauri::command]
async fn open_data_dir(state: State<'_, Arc<SharedState>>) -> Result<(), String> {
    let path = state.storage.data_root();
    let _ = std::fs::create_dir_all(&path);
    reveal_in_file_manager(&path)
}

#[tauri::command]
async fn get_tasks(state: State<'_, Arc<SharedState>>) -> Result<Vec<GenerationTask>, String> {
    Ok(state.tasks.lock().await.clone())
}

#[tauri::command]
async fn get_prompt_history(
    state: State<'_, Arc<SharedState>>,
) -> Result<Vec<PromptHistoryItem>, String> {
    Ok(state.prompt_history.lock().await.clone())
}

#[tauri::command]
async fn clear_prompt_history(state: State<'_, Arc<SharedState>>) -> Result<(), String> {
    let mut guard = state.prompt_history.lock().await;
    guard.clear();
    let _ = state.storage.save_prompt_history(&guard);
    Ok(())
}

#[tauri::command]
async fn delete_prompt_history_item(
    state: State<'_, Arc<SharedState>>,
    item_id: String,
) -> Result<(), String> {
    let mut guard = state.prompt_history.lock().await;
    let before = guard.len();
    guard.retain(|x| x.id != item_id);
    if guard.len() != before {
        let _ = state.storage.save_prompt_history(&guard);
    }
    Ok(())
}

fn normalize_favorite_group(raw: Option<&str>) -> String {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.is_empty() {
        models::DEFAULT_FAVORITE_GROUP.to_string()
    } else {
        trimmed.chars().take(24).collect()
    }
}

fn ensure_default_group(groups: &mut Vec<String>) {
    if !groups.iter().any(|g| g == models::DEFAULT_FAVORITE_GROUP) {
        groups.insert(0, models::DEFAULT_FAVORITE_GROUP.to_string());
    }
}

/// 保留全部收藏与进行中任务，仅截断超出上限的非收藏已完成记录
fn trim_history_preserving_favorites(tasks: &mut Vec<GenerationTask>, max_unstarred: usize) {
    let mut unstarred_kept = 0usize;
    tasks.retain(|t| {
        if t.favorite || t.status == TaskStatus::Running || t.status == TaskStatus::Pending {
            true
        } else if unstarred_kept < max_unstarred {
            unstarred_kept += 1;
            true
        } else {
            false
        }
    });
}

#[tauri::command]
async fn clear_history(state: State<'_, Arc<SharedState>>) -> Result<(), String> {
    let mut guard = state.tasks.lock().await;
    let removed: Vec<GenerationTask> = guard
        .iter()
        .filter(|t| {
            !t.favorite && t.status != TaskStatus::Running && t.status != TaskStatus::Pending
        })
        .cloned()
        .collect();
    guard.retain(|t| {
        t.favorite || t.status == TaskStatus::Running || t.status == TaskStatus::Pending
    });
    let referenced = referenced_task_image_ids(&guard);
    remove_unreferenced_task_images(&state.storage, &removed, &referenced);
    let _ = state.storage.save_history(&guard);
    Ok(())
}

#[tauri::command]
async fn set_task_favorite(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    task_id: String,
    favorite: bool,
    group: Option<String>,
) -> Result<GenerationTask, String> {
    let target_group = if favorite {
        normalize_favorite_group(group.as_deref())
    } else {
        String::new()
    };

    let updated = {
        let mut guard = state.tasks.lock().await;
        let task = guard
            .iter_mut()
            .find(|t| t.id == task_id)
            .ok_or_else(|| "未找到对应的生成记录".to_string())?;
        task.favorite = favorite;
        task.favorite_group = target_group.clone();
        let cloned = task.clone();
        let _ = state.storage.save_history(&guard);
        cloned
    };

    if favorite {
        let mut s = state.settings.write().await;
        ensure_default_group(&mut s.favorite_groups);
        if !s.favorite_groups.iter().any(|g| g == &target_group) {
            s.favorite_groups.push(target_group.clone());
            let _ = state.storage.save_settings(&s);
        }
    }

    let _ = app.emit("task:updated", &updated);
    logger::info(
        if favorite {
            "已收藏生成记录"
        } else {
            "已取消收藏"
        },
        Some(&format!(
            "task={} · model={} · group={}",
            updated.id,
            updated.model,
            if favorite { target_group.as_str() } else { "-" }
        )),
    );
    Ok(updated)
}

#[tauri::command]
async fn create_favorite_group(
    state: State<'_, Arc<SharedState>>,
    name: String,
) -> Result<Vec<String>, String> {
    let trimmed: String = name.trim().chars().take(24).collect();
    if trimmed.is_empty() {
        return Err("分组名称不能为空".to_string());
    }
    let mut s = state.settings.write().await;
    ensure_default_group(&mut s.favorite_groups);
    if !s.favorite_groups.iter().any(|g| g == &trimmed) {
        s.favorite_groups.push(trimmed);
        state.storage.save_settings(&s).map_err(|e| e.to_string())?;
    }
    Ok(s.favorite_groups.clone())
}

#[tauri::command]
async fn rename_favorite_group(
    state: State<'_, Arc<SharedState>>,
    old_name: String,
    new_name: String,
) -> Result<Vec<String>, String> {
    let old_trimmed = old_name.trim();
    let new_trimmed: String = new_name.trim().chars().take(24).collect();
    if old_trimmed.is_empty() || new_trimmed.is_empty() {
        return Err("分组名称不能为空".to_string());
    }
    if old_trimmed == models::DEFAULT_FAVORITE_GROUP {
        return Err("默认分组不支持重命名".to_string());
    }
    if old_trimmed == new_trimmed {
        let s = state.settings.read().await;
        return Ok(s.favorite_groups.clone());
    }

    let groups = {
        let mut s = state.settings.write().await;
        ensure_default_group(&mut s.favorite_groups);
        if s.favorite_groups.iter().any(|g| g == &new_trimmed) {
            return Err(format!("分组「{}」已存在", new_trimmed));
        }
        if let Some(slot) = s
            .favorite_groups
            .iter_mut()
            .find(|g| g.as_str() == old_trimmed)
        {
            *slot = new_trimmed.clone();
        } else {
            s.favorite_groups.push(new_trimmed.clone());
        }
        state.storage.save_settings(&s).map_err(|e| e.to_string())?;
        s.favorite_groups.clone()
    };

    {
        let mut guard = state.tasks.lock().await;
        let mut changed = false;
        for t in guard.iter_mut() {
            if t.favorite && t.favorite_group == old_trimmed {
                t.favorite_group = new_trimmed.clone();
                changed = true;
            }
        }
        if changed {
            let _ = state.storage.save_history(&guard);
        }
    }

    Ok(groups)
}

#[tauri::command]
async fn delete_favorite_group(
    state: State<'_, Arc<SharedState>>,
    name: String,
) -> Result<Vec<String>, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == models::DEFAULT_FAVORITE_GROUP {
        return Err("默认分组不能删除".to_string());
    }

    let groups = {
        let mut s = state.settings.write().await;
        s.favorite_groups.retain(|g| g != trimmed);
        ensure_default_group(&mut s.favorite_groups);
        state.storage.save_settings(&s).map_err(|e| e.to_string())?;
        s.favorite_groups.clone()
    };

    {
        let mut guard = state.tasks.lock().await;
        let mut changed = false;
        for t in guard.iter_mut() {
            if t.favorite && t.favorite_group == trimmed {
                t.favorite_group = models::DEFAULT_FAVORITE_GROUP.to_string();
                changed = true;
            }
        }
        if changed {
            let _ = state.storage.save_history(&guard);
        }
    }

    Ok(groups)
}

#[tauri::command]
async fn delete_task(state: State<'_, Arc<SharedState>>, task_id: String) -> Result<(), String> {
    let comfy_runs = abort_task_and_take_comfy_runs(state.inner(), &task_id).await;
    interrupt_comfy_runs(state.inner(), comfy_runs).await;
    let mut guard = state.tasks.lock().await;
    let Some(idx) = guard.iter().position(|t| t.id == task_id) else {
        return Ok(());
    };
    let removed = guard.remove(idx);
    let referenced = referenced_task_image_ids(&guard);
    remove_unreferenced_task_images(&state.storage, std::slice::from_ref(&removed), &referenced);
    let _ = state.storage.save_history(&guard);
    Ok(())
}

fn reveal_in_file_manager(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn cleanup_expired_backups(
    state: State<'_, Arc<SharedState>>,
    days: Option<u32>,
) -> Result<BackupCleanupResult, String> {
    let settings = state.settings.read().await.clone();
    let retention = days.unwrap_or(settings.auto_cleanup_days).clamp(1, 3650);
    let favs: Vec<GenerationTask> = {
        let guard = state.tasks.lock().await;
        guard.iter().filter(|t| t.favorite).cloned().collect()
    };
    let res = state
        .storage
        .cleanup_expired_backups(&settings.backup_dir, retention, &favs)
        .map_err(|e| e.to_string())?;
    logger::info(
        "执行过期备份清理",
        Some(&format!(
            "保留={}天 · 删除目录={} · 删除文件={} · 释放={:.2}MB · 保护收藏目录={}",
            retention,
            res.removed_folders,
            res.removed_files,
            res.freed_bytes as f64 / (1024.0 * 1024.0),
            res.skipped_favorite_folders
        )),
    );
    Ok(res)
}

#[tauri::command]
async fn open_backup_dir(state: State<'_, Arc<SharedState>>) -> Result<(), String> {
    let settings = state.settings.read().await.clone();
    let dir = if settings.backup_dir.trim().is_empty() {
        models::default_backup_dir()
    } else {
        settings.backup_dir.clone()
    };
    let path = std::path::PathBuf::from(&dir);
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    reveal_in_file_manager(&path)
}

/// 打开某条历史记录对应的备份文件夹；该记录尚未落盘时回退打开备份根目录
#[tauri::command]
async fn open_task_folder(
    state: State<'_, Arc<SharedState>>,
    task_id: String,
) -> Result<String, String> {
    let settings = state.settings.read().await.clone();
    let task = {
        let guard = state.tasks.lock().await;
        guard.iter().find(|t| t.id == task_id).cloned()
    }
    .ok_or_else(|| "未找到对应的历史记录".to_string())?;
    let root = if settings.backup_dir.trim().is_empty() {
        models::default_backup_dir()
    } else {
        settings.backup_dir.clone()
    };
    let root_path = std::path::PathBuf::from(&root);
    std::fs::create_dir_all(&root_path).map_err(|e| e.to_string())?;
    let task_dir = state.storage.task_backup_dir(&root, &task);
    let target = if task_dir.exists() {
        task_dir
    } else {
        root_path
    };
    reveal_in_file_manager(&target)?;
    Ok(target.to_string_lossy().to_string())
}

#[tauri::command]
async fn get_bridge_status(state: State<'_, Arc<SharedState>>) -> Result<BridgeStatus, String> {
    let ps_found = *state.ps_window_found.read().await;
    Ok(state.bridge.status(ps_found).await)
}

#[tauri::command]
async fn reset_bridge_connection(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
) -> Result<BridgeStatus, String> {
    logger::warn(
        "重置桥接连接",
        Some("清空排队/挂起的桥接命令并重置文档状态"),
    );
    state.bridge.reset().await;
    let ps_found = *state.ps_window_found.read().await;
    let status = state.bridge.status(ps_found).await;
    let _ = app.emit("ps:status", &status);
    Ok(status)
}

#[tauri::command]
async fn open_logs_dir() -> Result<(), String> {
    let dir =
        logger::current_dir().unwrap_or_else(|| std::env::temp_dir().join("CanvasBridgePS-logs"));
    let _ = std::fs::create_dir_all(&dir);
    reveal_in_file_manager(&dir)
}

fn validate_external_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("链接地址不能为空".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err("仅支持打开 http:// 或 https:// 链接".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("链接地址格式无效: {}", e))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("仅支持打开 http:// 或 https:// 链接".to_string());
    }
    Ok(parsed.to_string())
}

#[tauri::command]
async fn open_external_url(url: String) -> Result<(), String> {
    let validated = validate_external_url(&url)?;
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&validated)
            .spawn()
            .map_err(|e| format!("无法打开浏览器: {}", e))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&validated)
            .spawn()
            .map_err(|e| format!("无法打开浏览器: {}", e))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&validated)
            .spawn()
            .map_err(|e| format!("无法打开浏览器: {}", e))?;
    }
    Ok(())
}

#[tauri::command]
async fn get_bridge_plugin_status(
    state: State<'_, Arc<SharedState>>,
) -> Result<plugin_install::BridgePluginStatus, String> {
    let manual = state.settings.read().await.custom_uxp_dir.clone();
    let manual = if manual.trim().is_empty() {
        None
    } else {
        Some(manual)
    };
    tokio::task::spawn_blocking(move || plugin_install::bridge_plugin_status(manual.as_deref()))
        .await
        .map_err(|e| format!("检测插件状态任务异常: {}", e))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn install_bridge_plugin(
    state: State<'_, Arc<SharedState>>,
) -> Result<plugin_install::BridgePluginStatus, String> {
    let manual = state.settings.read().await.custom_uxp_dir.clone();
    let manual = if manual.trim().is_empty() {
        None
    } else {
        Some(manual)
    };
    logger::info("开始安装桥接插件", manual.as_deref());
    let result = tokio::task::spawn_blocking(move || {
        plugin_install::install_bridge_plugin(manual.as_deref())
    })
    .await
    .map_err(|e| format!("安装桥接插件任务异常: {}", e))?;
    match result {
        Ok(status) => {
            logger::ok(
                "桥接插件安装完成",
                Some(&format!(
                    "版本={} · {}",
                    status.version,
                    status.installed_paths.join(" · ")
                )),
            );
            Ok(status)
        }
        Err(e) => {
            logger::error("桥接插件安装失败", Some(&e.to_string()));
            Err(e.to_string())
        }
    }
}

#[tauri::command]
fn resolve_uxp_dir(path: String) -> Result<String, String> {
    plugin_install::resolve_manual_uxp_dir(&path)
        .map(|p| p.to_string_lossy().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_capture_preview(
    state: State<'_, Arc<SharedState>>,
    capture_id: String,
) -> Result<String, String> {
    let storage = state.storage.clone();
    tokio::task::spawn_blocking(move || {
        if storage.has_image(&capture_id) {
            return Ok(AppStorage::image_protocol_url(&capture_id, None));
        }
        let bytes = storage
            .read_png(&capture_id)
            .map_err(|e| format!("原图已不存在: {}", e))?;
        Ok(AppStorage::make_preview_data_url(&bytes))
    })
    .await
    .map_err(|e| format!("读取原图任务异常: {}", e))?
}

#[tauri::command]
async fn get_image_preview(
    state: State<'_, Arc<SharedState>>,
    image_id: String,
) -> Result<String, String> {
    let storage = state.storage.clone();
    tokio::task::spawn_blocking(move || {
        if storage.has_image(&image_id) {
            return Ok(AppStorage::image_protocol_url(&image_id, None));
        }
        let bytes = storage
            .read_png(&image_id)
            .map_err(|e| format!("原尺寸图片已不存在: {}", e))?;
        Ok(AppStorage::make_preview_data_url(&bytes))
    })
    .await
    .map_err(|e| format!("读取图片任务异常: {}", e))?
}

#[tauri::command]
async fn capture_from_ps(
    state: State<'_, Arc<SharedState>>,
    mode: String,
    max_edge: Option<u32>,
    context_padding_pct: Option<u32>,
) -> Result<CapturedImage, String> {
    let started = Instant::now();
    let settings = state.settings.read().await.clone();
    let edge = max_edge.unwrap_or(settings.capture_max_edge);
    let padding = context_padding_pct
        .unwrap_or(if mode == "document" {
            0
        } else {
            settings.context_padding_pct
        })
        .min(60);
    logger::info(
        "开始捕获画布",
        Some(&format!(
            "mode={} · maxEdge={} · contextPaddingPct={} · 上传上限={}MB · 图片保存目录={}",
            mode,
            edge,
            padding,
            settings.capture_upload_limit_mb,
            settings.backup_dir
        )),
    );
    let val = state
        .bridge
        .call_ps(
            "capture",
            json!({ "mode": mode, "maxEdge": edge, "contextPaddingPct": padding }),
            45,
        )
        .await
        .map_err(|e| {
            logger::error("捕获画布失败", Some(&format!("mode={} · {}", mode, e)));
            e.to_string()
        })?;
    let mut captured = serde_json::from_value::<CapturedImage>(val).map_err(|e| {
        let msg = format!("解析捕获结果失败: {}", e);
        logger::error("捕获结果解析失败", Some(&msg));
        msg
    })?;
    if captured.preview_data_url.is_empty() {
        captured.preview_data_url = AppStorage::image_protocol_url(&captured.id, None);
    }
    if settings.backup_original && !settings.backup_dir.trim().is_empty() {
        // 原图备份保存完整画布（而不是选区裁图）：同一文档会话内只备份一次；
        // 延迟 2.5s 到空闲窗口执行，避免立刻与用户的下一步选区/生图/回贴抢占 PS 模态锁
        let doc_key = format!(
            "{}::{}x{}::{}",
            captured.doc_title, captured.doc_width, captured.doc_height, settings.backup_dir
        );
        let first_backup_for_doc = {
            let mut guard = state.backed_up_docs.lock().await;
            guard.insert(doc_key)
        };
        if first_backup_for_doc {
            let need_separate_full = captured.is_selection || edge < 4096;
            if need_separate_full {
                let shared = state.inner().clone();
                let backup_dir = settings.backup_dir.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(2500)).await;
                    match shared
                        .bridge
                        .call_ps(
                            "capture",
                            json!({ "mode": "document", "maxEdge": 4096 }),
                            45,
                        )
                        .await
                    {
                        Ok(v) => {
                            if let Ok(orig) = serde_json::from_value::<CapturedImage>(v) {
                                let st = shared.storage.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    if let Err(e) = st.backup_capture_image(&backup_dir, &orig) {
                                        logger::warn(
                                            "保存 original.png 失败",
                                            Some(&e.to_string()),
                                        );
                                    }
                                    st.remove_image(&orig.id);
                                })
                                .await;
                            }
                        }
                        Err(e) => {
                            logger::warn("后台备份整图原图失败", Some(&e.to_string()));
                        }
                    }
                });
            } else {
                let st = state.storage.clone();
                let backup_dir = settings.backup_dir.clone();
                let cap_clone = captured.clone();
                tokio::spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Err(e) = st.backup_capture_image(&backup_dir, &cap_clone) {
                            logger::warn("保存 original.png 失败", Some(&e.to_string()));
                        }
                    })
                    .await;
                });
            }
        }
    }
    logger::ok(
        "捕获完成",
        Some(&format!(
            "id={} · {} {}×{} · 来源={} · 耗时={}ms",
            captured.id,
            if captured.is_selection {
                "选区"
            } else {
                "整图"
            },
            captured.width,
            captured.height,
            captured.doc_title,
            started.elapsed().as_millis()
        )),
    );
    Ok(captured)
}

fn format_place_verify(res: &serde_json::Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(above) = res
        .get("placedAboveLayerName")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("位于「{}」上方", above));
    }
    if let Some(dpi) = res.get("docResolution").and_then(|v| v.as_f64()) {
        parts.push(format!("DPI={:.0}", dpi));
    }
    if let Some(t) = res.get("targetBounds") {
        if let (Some(l), Some(tp), Some(w), Some(h)) = (
            t.get("left").and_then(|v| v.as_i64()),
            t.get("top").and_then(|v| v.as_i64()),
            t.get("width").and_then(|v| v.as_i64()),
            t.get("height").and_then(|v| v.as_i64()),
        ) {
            parts.push(format!("目标=({},{} {}×{})", l, tp, w, h));
        }
    }
    if let Some(a) = res.get("actualBounds") {
        if let (Some(l), Some(tp), Some(w), Some(h)) = (
            a.get("left").and_then(|v| v.as_i64()),
            a.get("top").and_then(|v| v.as_i64()),
            a.get("width").and_then(|v| v.as_i64()),
            a.get("height").and_then(|v| v.as_i64()),
        ) {
            parts.push(format!("实际=({},{} {}×{})", l, tp, w, h));
        }
    }
    if let Some(d) = res.get("delta") {
        if let (Some(dx), Some(dy), Some(dw), Some(dh)) = (
            d.get("dx").and_then(|v| v.as_i64()),
            d.get("dy").and_then(|v| v.as_i64()),
            d.get("dw").and_then(|v| v.as_i64()),
            d.get("dh").and_then(|v| v.as_i64()),
        ) {
            parts.push(format!("误差=(Δx={},Δy={},Δw={},Δh={})", dx, dy, dw, dh));
        }
    }
    if let Some(applied) = res.get("maskApplied").and_then(|v| v.as_bool()) {
        let mode = res
            .get("maskMode")
            .and_then(|v| v.as_str())
            .unwrap_or("none");
        let feather = res
            .get("maskFeatherPx")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if applied {
            parts.push(format!("蒙版={}羽化={}px", mode, feather));
        } else if let Some(err) = res
            .get("maskError")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            parts.push(format!("蒙版失败={}", err));
        } else {
            parts.push(format!("蒙版=未添加({})", mode));
        }
    }
    parts.join(" · ")
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn place_image_to_ps(
    state: State<'_, Arc<SharedState>>,
    image_id: String,
    layer_name: Option<String>,
    fit_mode: Option<String>,
    bounds: Option<SelectionBounds>,
    task_id: Option<String>,
    expected_doc_id: Option<i64>,
    preserve_aspect: Option<bool>,
    replace_layer_id: Option<i64>,
    apply_mask: Option<bool>,
    mask_feather_px: Option<u32>,
    mask_image_id: Option<String>,
    selection_bounds: Option<SelectionBounds>,
) -> Result<serde_json::Value, String> {
    let started = Instant::now();
    let settings = state.settings.read().await.clone();
    let layer = layer_name.unwrap_or_else(|| "Canvas Bridge AI".to_string());
    let fit = fit_mode.unwrap_or_else(|| settings.default_fit_mode.clone());
    let keep_aspect = preserve_aspect.unwrap_or(false);
    let mask_id = mask_image_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let effective_apply_mask = fit == "selection"
        && (selection_bounds.is_some() || mask_id.is_some())
        && match apply_mask {
            Some(v) => v,
            None => settings.auto_apply_selection_mask,
        };
    let effective_mask_feather_px = mask_feather_px
        .unwrap_or(settings.mask_feather_px)
        .clamp(0, 64);
    logger::info(
        "开始回贴 PS",
        Some(&format!(
            "image={} · task={} · fit={} · 等比={} · layer={} · bounds={} · applyMask={} · maskFeatherPx={}",
            image_id,
            task_id.as_deref().unwrap_or("-"),
            fit,
            keep_aspect,
            layer,
            bounds
                .as_ref()
                .map(|b| format!("{},{},{},{}", b.left, b.top, b.right, b.bottom))
                .unwrap_or_else(|| "无".to_string()),
            effective_apply_mask,
            effective_mask_feather_px
        )),
    );
    let res = state
        .bridge
        .call_ps(
            "place_image",
            json!({
                "imageId": image_id,
                "layerName": layer,
                "fitMode": fit,
                "bounds": bounds,
                "expectedDocId": expected_doc_id,
                "preserveAspect": keep_aspect,
                "replaceLayerId": replace_layer_id,
                "applyMask": effective_apply_mask,
                "maskFeatherPx": effective_mask_feather_px,
                "maskImageId": mask_id,
                "selectionBounds": selection_bounds,
            }),
            30,
        )
        .await
        .map_err(|e| {
            logger::error(
                "回贴 PS 失败",
                Some(&format!(
                    "image={} · task={} · {}",
                    image_id,
                    task_id.as_deref().unwrap_or("-"),
                    e
                )),
            );
            e.to_string()
        })?;

    let returned_layer_id = res.get("layerId").and_then(|v| v.as_i64());
    let mut placed_task: Option<GenerationTask> = None;
    let history_snapshot = if let Some(tid) = task_id.clone() {
        let mut guard = state.tasks.lock().await;
        if let Some(t) = guard.iter_mut().find(|x| x.id == tid) {
            t.placed = true;
            if returned_layer_id.is_some() {
                t.placed_layer_id = returned_layer_id;
            }
            placed_task = Some(t.clone());
        }
        Some(guard.clone())
    } else {
        None
    };

    if settings.return_focus_to_ps {
        let _ = win32_dock::focus_photoshop();
    }

    // 历史写盘与备份归档下沉到后台阻塞线程，让回贴操作零延迟返回
    let st_bg = state.storage.clone();
    let keep_placed_backup = settings.save_ai_images
        && settings.keep_placed_only
        && !settings.backup_dir.trim().is_empty();
    let backup_dir_bg = settings.backup_dir.clone();
    let keep_latest_bg = settings.keep_latest_only;
    let save_crop_bg = settings.save_selection_crop;
    let img_id_bg = image_id.clone();
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(hist) = history_snapshot {
                let _ = st_bg.save_history(&hist);
            }
            if keep_placed_backup {
                if let Some(task) = placed_task {
                    if let Err(e) = st_bg.backup_generated_image(
                        &backup_dir_bg,
                        &task,
                        &img_id_bg,
                        keep_latest_bg,
                        save_crop_bg,
                    ) {
                        logger::warn(
                            "回贴后归档生成图失败",
                            Some(&format!("task={} · image={} · {}", task.id, img_id_bg, e)),
                        );
                    }
                }
            }
        })
        .await;
    });

    let verify = format_place_verify(&res);
    logger::ok(
        "回贴 PS 完成",
        Some(&if verify.is_empty() {
            format!(
                "image={} · task={} · 耗时={}ms",
                image_id,
                task_id.as_deref().unwrap_or("-"),
                started.elapsed().as_millis()
            )
        } else {
            format!(
                "image={} · task={} · {} · 耗时={}ms",
                image_id,
                task_id.as_deref().unwrap_or("-"),
                verify,
                started.elapsed().as_millis()
            )
        }),
    );
    Ok(res)
}

#[tauri::command]
async fn get_proxy_status(
    state: State<'_, Arc<SharedState>>,
) -> Result<net_proxy::ProxyStatus, String> {
    let settings = state.settings.read().await.clone();
    Ok(net_proxy::resolve_proxy_status(
        &settings.proxy_mode,
        &settings.proxy_url,
    ))
}

#[tauri::command]
async fn fetch_provider_models(
    state: State<'_, Arc<SharedState>>,
    profile: ProviderProfile,
) -> Result<FetchModelsResult, String> {
    let started = Instant::now();
    let settings = state.settings.read().await.clone();
    let (client, proxy_st) = state.http_pool.client_for(&settings).await;
    let proxy_label = proxy_st.effective_proxy.as_deref().unwrap_or("直连");
    logger::info(
        "开始拉取模型列表",
        Some(&format!(
            "provider={} · protocol={:?} · url={} · 网络={}({})",
            profile.name, profile.protocol, profile.base_url, proxy_st.source, proxy_label
        )),
    );
    match providers::fetch_models(&client, &profile).await {
        Ok(mut res) => {
            if profile.protocol == ProviderProtocol::ComfyUi {
                let wfs = state.storage.load_comfy_workflows();
                let wf_names: Vec<String> = wfs.into_iter().map(|w| w.name).collect();
                res.image_models = wf_names.clone();
                res.all_models = wf_names;
                res.total = res.all_models.len();
                if res.total == 0 {
                    res.warning = Some(
                        "ComfyUI 服务已连通！请点击下方「导入工作流」添加 ComfyUI Export (API) JSON 或 ComfyUI 生成的 PNG 原图。".to_string(),
                    );
                }
            }
            if let Some(ref w) = res.warning {
                logger::warn("拉取模型列表提示", Some(w));
            }
            logger::ok(
                "拉取模型列表完成",
                Some(&format!(
                    "provider={} · 全部={} · 生图={} · 耗时={}ms",
                    profile.name,
                    res.total,
                    res.image_models.len(),
                    started.elapsed().as_millis()
                )),
            );
            Ok(res)
        }
        Err(e) => {
            logger::error(
                "拉取模型列表失败",
                Some(&format!(
                    "provider={} · {} · {}",
                    profile.name, profile.base_url, e
                )),
            );
            Err(e.to_string())
        }
    }
}

#[tauri::command]
async fn list_comfy_workflows(
    state: State<'_, Arc<SharedState>>,
) -> Result<Vec<ComfyWorkflowItem>, String> {
    Ok(state.storage.load_comfy_workflows())
}

#[tauri::command]
async fn list_comfy_workflow_templates() -> Result<Vec<ComfyWorkflowItem>, String> {
    Ok(providers::builtin_comfy_workflow_templates())
}

#[tauri::command]
async fn fetch_comfy_catalog(
    state: State<'_, Arc<SharedState>>,
    profile: ProviderProfile,
) -> Result<ComfyModelCatalog, String> {
    let settings = state.settings.read().await.clone();
    let (client, _) = state.http_pool.client_for(&settings).await;
    providers::fetch_comfy_catalog(&client, &profile)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn inspect_comfy_workflow(
    raw_json: String,
    suggested_name: Option<String>,
) -> Result<ComfyWorkflowInspectResult, String> {
    providers::inspect_workflow_json(&raw_json, suggested_name).map_err(|e| e.to_string())
}

#[tauri::command]
async fn inspect_comfy_workflow_file(path: String) -> Result<ComfyWorkflowInspectResult, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("请选择工作流文件（.json 或 ComfyUI 生成的 .png）".to_string());
    }
    let p = std::path::Path::new(trimmed);
    let mut file = std::fs::File::open(p).map_err(|e| format!("读取工作流文件失败: {}", e))?;
    let mut buf = Vec::new();
    file.by_ref()
        .take(MAX_WORKFLOW_FILE_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取工作流文件失败: {}", e))?;
    if buf.len() > MAX_WORKFLOW_FILE_BYTES {
        return Err(
            "工作流文件过大（超过 32 MB 限制），请确认选择了正确的 .json 或 .png 文件".to_string(),
        );
    }
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let raw_json = if ext == "png" {
        providers::extract_prompt_json_from_png(&buf).ok_or_else(|| {
            "该 PNG 未包含 ComfyUI API 工作流元数据（tEXt/iTXt:prompt），请改用 ComfyUI 菜单「Workflow → Export (API)」导出的 .json 文件".to_string()
        })?
    } else {
        String::from_utf8(buf).map_err(|_| "工作流 JSON 不是有效的 UTF-8 文本".to_string())?
    };
    providers::inspect_workflow_json(&raw_json, stem).map_err(|e| e.to_string())
}

#[tauri::command]
async fn inspect_comfy_workflow_content(
    filename: String,
    content_base64: String,
) -> Result<ComfyWorkflowInspectResult, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(content_base64.trim())
        .map_err(|e| format!("读取拖入的工作流文件失败: {}", e))?;
    if bytes.len() > MAX_WORKFLOW_FILE_BYTES {
        return Err("工作流文件过大（超过 32 MB 限制）".to_string());
    }
    let path = std::path::Path::new(&filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string);
    let is_png = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("png"))
        .unwrap_or(false);
    let raw_json = if is_png {
        providers::extract_prompt_json_from_png(&bytes).ok_or_else(|| {
            "该 PNG 未包含 ComfyUI 工作流元数据，请选择 ComfyUI 输出原图或 API JSON。".to_string()
        })?
    } else {
        String::from_utf8(bytes).map_err(|_| "工作流 JSON 不是有效的 UTF-8 文本".to_string())?
    };
    providers::inspect_workflow_json(&raw_json, stem).map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_comfy_workflow(
    state: State<'_, Arc<SharedState>>,
    item: ComfyWorkflowItem,
) -> Result<Vec<ComfyWorkflowItem>, String> {
    if item.name.trim().is_empty() {
        return Err("请填写工作流名称".to_string());
    }
    let list = state
        .storage
        .upsert_comfy_workflow(item.clone())
        .map_err(|e| e.to_string())?;
    logger::ok(
        "已保存 ComfyUI 工作流",
        Some(&format!("name={} · 总数={}", item.name, list.len())),
    );
    Ok(list)
}

#[tauri::command]
async fn delete_comfy_workflow(
    state: State<'_, Arc<SharedState>>,
    workflow_id: String,
) -> Result<Vec<ComfyWorkflowItem>, String> {
    let list = state
        .storage
        .delete_comfy_workflow(&workflow_id)
        .map_err(|e| e.to_string())?;
    logger::info(
        "已删除 ComfyUI 工作流",
        Some(&format!("id={} · 剩余={}", workflow_id, list.len())),
    );
    Ok(list)
}

#[tauri::command]
async fn fetch_sd_webui_resources(profile: ProviderProfile) -> Result<SdWebUiResources, String> {
    let started = Instant::now();
    match providers::fetch_sd_webui_resources(&profile).await {
        Ok(res) => {
            logger::ok(
                "拉取本地 SD 资源完成",
                Some(&format!(
                    "LoRA={} · 采样器={} · 调度器={} · VAE={} · 放大算法={} · 耗时={}ms",
                    res.loras.len(),
                    res.samplers.len(),
                    res.schedulers.len(),
                    res.vaes.len(),
                    res.upscalers.len(),
                    started.elapsed().as_millis()
                )),
            );
            Ok(res)
        }
        Err(e) => {
            logger::warn("拉取本地 SD 资源失败", Some(&e.to_string()));
            Err(e.to_string())
        }
    }
}

#[tauri::command]
async fn query_provider_balance(
    state: State<'_, Arc<SharedState>>,
    profile: ProviderProfile,
) -> Result<ProviderBalance, String> {
    let started = Instant::now();
    let settings = state.settings.read().await.clone();
    let (client, _) = state.http_pool.client_for(&settings).await;
    match providers::fetch_provider_balance(&client, &profile).await {
        Ok(res) => {
            if res.supported {
                logger::ok(
                    "查询渠道余额成功",
                    Some(&format!(
                        "provider={} · {} · 耗时={}ms",
                        profile.name,
                        res.summary,
                        started.elapsed().as_millis()
                    )),
                );
            }
            Ok(res)
        }
        Err(e) => {
            logger::warn(
                "查询渠道余额失败",
                Some(&format!("provider={} · {}", profile.name, e)),
            );
            Err(e.to_string())
        }
    }
}

#[tauri::command]
async fn polish_prompt(
    state: State<'_, Arc<SharedState>>,
    profile_id: String,
    prompt: String,
    model: String,
    polish_model: String,
    is_edit: bool,
    lock_shape: Option<bool>,
) -> Result<String, String> {
    let started = Instant::now();
    let settings = state.settings.read().await.clone();
    let profile = settings
        .profiles
        .iter()
        .find(|p| p.id == profile_id)
        .cloned()
        .ok_or_else(|| "未找到对应的 AI 供应商配置".to_string())?;
    let lock = lock_shape.unwrap_or(settings.lock_shape_on_edit);
    logger::info(
        "开始 AI 润饰提示词",
        Some(&format!(
            "provider={} · polishModel={} · 生图模型={} · 输入={}字 · 修图模式={} · 锁形保边={}",
            profile.name,
            polish_model,
            model,
            prompt.chars().count(),
            is_edit,
            lock
        )),
    );
    let (client, _) = state.http_pool.client_for(&settings).await;
    match providers::polish_prompt(
        &client,
        &profile,
        &prompt,
        &model,
        &polish_model,
        is_edit,
        lock,
    )
    .await
    {
        Ok(text) => {
            logger::ok(
                "AI 润饰完成",
                Some(&format!(
                    "provider={} · 输出={}字 · 耗时={}ms",
                    profile.name,
                    text.chars().count(),
                    started.elapsed().as_millis()
                )),
            );
            Ok(text)
        }
        Err(e) => {
            logger::error(
                "AI 润饰失败",
                Some(&format!(
                    "provider={} · model={} · {}",
                    profile.name, polish_model, e
                )),
            );
            Err(e.to_string())
        }
    }
}

const STALE_CAPTURE_MESSAGE: &str =
    "当前 PS 选区图像缓存已失效，请在 Photoshop 中重新捕获选区后再试";

fn resolve_capture_image(
    capture_id: Option<&str>,
    read_png: impl FnOnce(&str) -> anyhow::Result<Vec<u8>>,
) -> Result<Option<Vec<u8>>, String> {
    let Some(capture_id) = capture_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    read_png(capture_id)
        .map(Some)
        .map_err(|_| STALE_CAPTURE_MESSAGE.to_string())
}

/// 汇总历史任务仍在引用的图片 ID（捕获图、选区蒙版图、生成结果图）
fn referenced_task_image_ids(tasks: &[GenerationTask]) -> HashSet<String> {
    let mut referenced: HashSet<String> = HashSet::new();
    for task in tasks {
        if let Some(ref cid) = task.capture_id {
            referenced.insert(cid.clone());
        }
        if let Some(ref mid) = task.mask_image_id {
            referenced.insert(mid.clone());
        }
        for img in &task.results {
            referenced.insert(img.id.clone());
        }
    }
    referenced
}

/// 删除任务时清理不再被引用的捕获图、蒙版图与生成图
fn remove_unreferenced_task_images(
    storage: &AppStorage,
    removed: &[GenerationTask],
    referenced: &HashSet<String>,
) {
    for task in removed {
        if let Some(ref cid) = task.capture_id {
            if !referenced.contains(cid) {
                storage.remove_image(cid);
            }
        }
        if let Some(ref mid) = task.mask_image_id {
            if !referenced.contains(mid) {
                storage.remove_image(mid);
            }
        }
        for img in &task.results {
            if !referenced.contains(&img.id) {
                storage.remove_image(&img.id);
            }
        }
    }
}

#[tauri::command]
async fn submit_generation(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    req: GenerateRequest,
) -> Result<GenerationTask, String> {
    let capture_bytes = resolve_capture_image(req.capture_id.as_deref(), |capture_id| {
        state.storage.read_png(capture_id)
    })?;
    let settings = state.settings.read().await.clone();
    let profile = settings
        .profiles
        .iter()
        .find(|p| p.id == req.profile_id)
        .cloned()
        .ok_or_else(|| "未找到对应的 AI 供应商配置".to_string())?;

    if req.prompt.trim().is_empty() {
        return Err("请先输入提示词".to_string());
    }

    let mask_png: Option<Vec<u8>> = match req
        .mask_image_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        Some(mask_id) => Some(state.storage.read_png(mask_id).map_err(|e| {
            format!("选区蒙版图已失效，请重新捕获选区后再试: {}", e)
        })?),
        None => None,
    };
    let effective_mask_feather_px = req
        .mask_feather_px
        .unwrap_or(settings.mask_feather_px)
        .clamp(0, 64);
    let effective_apply_mask = req.apply_mask.unwrap_or_else(|| {
        req.fit_mode.trim() == "selection"
            && settings.auto_apply_selection_mask
            && (req.selection_bounds.is_some()
                || req.mask_image_id.is_some()
                || req.capture_bounds.is_some())
    });
    let auto_place_apply_mask = effective_apply_mask
        && req.fit_mode.trim() == "selection"
        && (req.selection_bounds.is_some() || req.mask_image_id.is_some());

    let task_id = format!("task_{}", Uuid::new_v4().simple());
    let fallback_model = if !req.model.trim().is_empty() {
        req.model.trim().to_string()
    } else {
        profile.default_model.clone()
    };
    let mut slots: Vec<GenerationSlot> = if req.slots.is_empty() {
        let n = req.count.clamp(1, 4) as usize;
        (0..n)
            .map(|_| GenerationSlot {
                profile_id: req.profile_id.clone(),
                model: fallback_model.clone(),
            })
            .collect()
    } else {
        req.slots
            .iter()
            .take(4)
            .map(|s| {
                let pid = if s.profile_id.trim().is_empty() {
                    req.profile_id.clone()
                } else {
                    s.profile_id.trim().to_string()
                };
                let model = if s.model.trim().is_empty() {
                    settings
                        .profiles
                        .iter()
                        .find(|p| p.id == pid)
                        .map(|p| p.default_model.clone())
                        .unwrap_or_default()
                } else {
                    s.model.trim().to_string()
                };
                GenerationSlot {
                    profile_id: pid,
                    model,
                }
            })
            .collect()
    };
    if slots.is_empty() {
        slots.push(GenerationSlot {
            profile_id: req.profile_id.clone(),
            model: fallback_model.clone(),
        });
    }

    let mut resolved: Vec<(ProviderProfile, String)> = Vec::new();
    for (idx, slot) in slots.iter().enumerate() {
        let prof = settings
            .profiles
            .iter()
            .find(|p| p.id == slot.profile_id)
            .cloned()
            .ok_or_else(|| format!("第 {} 张：未找到供应商配置", idx + 1))?;
        if prof.base_url.trim().is_empty() && prof.protocol != ProviderProtocol::RunningHub {
            return Err(format!(
                "第 {} 张：供应商「{}」未填写 Base URL",
                idx + 1,
                prof.name
            ));
        }
        if prof.api_key.trim().is_empty()
            && !matches!(
                prof.protocol,
                ProviderProtocol::SdWebUi | ProviderProtocol::ComfyUi
            )
        {
            return Err(format!(
                "第 {} 张：供应商「{}」未填写 API Key",
                idx + 1,
                prof.name
            ));
        }
        if !prof.supports_image {
            return Err(format!(
                "第 {} 张：供应商「{}」未开启支持图像能力",
                idx + 1,
                prof.name
            ));
        }
        let allow_empty_model = prof.protocol == ProviderProtocol::SdWebUi
            || prof.protocol == ProviderProtocol::ComfyUi
            || (prof.protocol == ProviderProtocol::RunningHub && !prof.auth_code.trim().is_empty());
        if slot.model.trim().is_empty() && !allow_empty_model {
            return Err(format!("第 {} 张：未选择模型", idx + 1));
        }
        let slot_model = if prof.protocol == ProviderProtocol::ComfyUi {
            let lookup = if !slot.model.trim().is_empty() {
                slot.model.trim().to_string()
            } else if let Some(ref wid) = req.comfy_workflow_id {
                wid.trim().to_string()
            } else {
                String::new()
            };
            let wf = if !lookup.is_empty() {
                state.storage.get_comfy_workflow(&lookup)
            } else {
                state.storage.load_comfy_workflows().into_iter().next()
            };
            let Some(wf) = wf else {
                return Err(format!(
                    "第 {} 张：未找到可用的 ComfyUI 工作流，请先点击「工作流管理」导入 ComfyUI Export (API) JSON 或 PNG",
                    idx + 1
                ));
            };
            wf.name
        } else if slot.model.trim().is_empty() && prof.protocol == ProviderProtocol::SdWebUi {
            "本地当前模型".to_string()
        } else {
            slot.model.clone()
        };
        resolved.push((prof, slot_model));
    }

    let mut model_names: Vec<String> = Vec::new();
    let mut provider_names: Vec<String> = Vec::new();
    for (p, m) in &resolved {
        if !model_names.contains(m) {
            model_names.push(m.clone());
        }
        if !provider_names.contains(&p.name) {
            provider_names.push(p.name.clone());
        }
    }
    let task_model = model_names.join(" / ");
    let task_profile_name = provider_names.join(" + ");

    let slot_desc = resolved
        .iter()
        .map(|(p, m)| format!("{}/{}", p.name, m))
        .collect::<Vec<_>>()
        .join(" | ");
    logger::info(
        "提交生成任务",
        Some(&format!(
            "task={} · 张数={} · {} · 比例={} · 清晰度={} · 捕获={} · 参考图={} · 自动回贴={} · fit={} · prompt={}字",
            task_id,
            resolved.len(),
            slot_desc,
            req.aspect_ratio,
            req.resolution_tier,
            req.capture_id.as_deref().unwrap_or("无"),
            req.reference_images.len(),
            req.auto_place,
            req.fit_mode,
            req.prompt.chars().count()
        )),
    );

    // 记录历史提示词：相同内容去重置顶，最多保留 50 条
    {
        let trimmed_prompt = req.prompt.trim().to_string();
        let mut guard = state.prompt_history.lock().await;
        guard.retain(|x| x.prompt.trim() != trimmed_prompt);
        guard.insert(
            0,
            PromptHistoryItem {
                id: format!("ph_{}", Uuid::new_v4().simple()),
                prompt: trimmed_prompt,
                created_at: Utc::now().to_rfc3339(),
                model: task_model.clone(),
            },
        );
        guard.truncate(50);
        let _ = state.storage.save_prompt_history(&guard);
    }

    let task = GenerationTask {
        id: task_id.clone(),
        created_at: Utc::now().to_rfc3339(),
        profile_name: task_profile_name,
        model: task_model,
        prompt: req.prompt.clone(),
        status: TaskStatus::Running,
        status_text: "正在调用模型生成...".to_string(),
        error: None,
        results: vec![],
        capture_id: req.capture_id.clone(),
        capture_bounds: req.capture_bounds.clone(),
        capture_doc_id: req.capture_doc_id,
        source_name: req.source_name.clone(),
        selection_bounds: req.selection_bounds.clone(),
        mask_image_id: req.mask_image_id.clone(),
        profile_id: req.profile_id.clone(),
        slots: slots.clone(),
        aspect_ratio: req.aspect_ratio.clone(),
        resolution_tier: req.resolution_tier.clone(),
        count: slots.len().clamp(1, 4) as u8,
        auto_place: req.auto_place,
        fit_mode: req.fit_mode.clone(),
        placed: false,
        placed_layer_id: None,
        duration_ms: None,
        favorite: false,
        favorite_group: String::new(),
    };

    {
        let mut guard = state.tasks.lock().await;
        guard.insert(0, task.clone());
        trim_history_preserving_favorites(&mut guard, 80);
        let _ = state.storage.save_history(&guard);
    }
    let _ = app.emit("task:updated", &task);

    if settings.return_focus_to_ps {
        let _ = win32_dock::focus_photoshop();
    }

    let shared = state.inner().clone();
    let app_clone = app.clone();
    let tid = task_id.clone();
    let cancel_flag = {
        let mut tracker = shared.comfy_runs.lock().unwrap_or_else(|e| e.into_inner());
        tracker.register_task(&tid)
    };

    let handle = tokio::spawn(async move {
        let _comfy_cleanup = ComfyTaskCleanup {
            shared: shared.clone(),
            task_id: tid.clone(),
        };
        let started = Instant::now();
        let mut primary_image =
            capture_bytes.map(|bytes| ("canvas.png".to_string(), "image/png".to_string(), bytes));
        let mut reference_images: Vec<(String, String, Vec<u8>)> = Vec::new();
        for (idx, r) in req.reference_images.iter().enumerate() {
            let clean: String = r.base64.chars().filter(|c| !c.is_whitespace()).collect();
            let payload = match clean.find("base64,") {
                Some(pos) => &clean[pos + 7..],
                None => clean.as_str(),
            };
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(payload) {
                let name = if r.name.is_empty() {
                    format!("ref_{}.png", idx + 1)
                } else {
                    r.name.clone()
                };
                let mime = if r.mime.is_empty() {
                    "image/png".to_string()
                } else {
                    r.mime.clone()
                };
                reference_images.push((name, mime, bytes));
            }
        }

        // 部分生图模型要求输入图片短边不小于 240px，过小的选区裁图会被上游直接拒绝
        for item in primary_image.iter_mut().chain(reference_images.iter_mut()) {
            if let Some(big) = upscale_if_too_small(&item.2) {
                item.2 = big;
                item.1 = "image/png".to_string();
            }
        }
        let mut input_images = Vec::new();
        if let Some(image) = &primary_image {
            input_images.push(image.clone());
        }
        input_images.extend(reference_images.iter().cloned());

        let slot_count = resolved.len();

        struct GenGroup {
            profile: ProviderProfile,
            model: String,
            indices: Vec<usize>,
        }
        let mut groups: Vec<GenGroup> = Vec::new();
        for (idx, (prof, model)) in resolved.into_iter().enumerate() {
            if let Some(g) = groups
                .iter_mut()
                .find(|g| g.profile.id == prof.id && g.model == model)
            {
                g.indices.push(idx);
            } else {
                groups.push(GenGroup {
                    profile: prof,
                    model,
                    indices: vec![idx],
                });
            }
        }

        // 使用 JoinSet：当外层任务被 cancel_task abort 时，JoinSet drop 会自动 abort 所有上游 HTTP 请求
        let effective_prompt = providers::apply_lock_shape_constraint(
            &req.prompt,
            !input_images.is_empty(),
            req.lock_shape,
        );
        let (gen_client, gen_proxy) = {
            let cur_settings = shared.settings.read().await.clone();
            shared.http_pool.client_for(&cur_settings).await
        };
        if let Some(ref p) = gen_proxy.effective_proxy {
            logger::info(
                "生图网络通道",
                Some(&format!("{} ({})", gen_proxy.source, p)),
            );
        }
        let proxy_active = gen_proxy.effective_proxy.is_some();
        let mut join_set = tokio::task::JoinSet::new();
        for group in groups {
            let client = gen_client.clone();
            let profile = group.profile;
            let model = group.model;
            let provider_name = profile.name.clone();
            let indices = group.indices;
            let mut group_req = req.clone();
            group_req.prompt = effective_prompt.clone();
            group_req.model = model.clone();
            group_req.count = indices.len().clamp(1, 4) as u8;
            group_req.slots = Vec::new();
            group_req.apply_mask = Some(effective_apply_mask);
            group_req.mask_feather_px = Some(effective_mask_feather_px);
            let images = input_images.clone();
            let primary = primary_image.clone();
            let references = reference_images.clone();
            let mask_png_for_group = mask_png.clone();
            let shared_for_group = shared.clone();
            let app_for_group = app_clone.clone();
            let tid_for_group = tid.clone();
            let cancel_flag_for_group = cancel_flag.clone();
            join_set.spawn(async move {
                let res = if profile.protocol == ProviderProtocol::ComfyUi {
                    let wf = shared_for_group
                        .storage
                        .get_comfy_workflow(&model)
                        .or_else(|| {
                            group_req
                                .comfy_workflow_id
                                .as_deref()
                                .and_then(|id| shared_for_group.storage.get_comfy_workflow(id))
                        });
                    match wf {
                        Some(wf_item) => {
                            let shared_prog = shared_for_group.clone();
                            let app_prog = app_for_group.clone();
                            let tid_prog = tid_for_group.clone();
                            let on_progress: providers::comfyui::ProgressCallback =
                                Arc::new(move |status_msg: String| {
                                    let sh = shared_prog.clone();
                                    let ap = app_prog.clone();
                                    let t_id = tid_prog.clone();
                                    tokio::spawn(async move {
                                        let snap = {
                                            let mut guard = sh.tasks.lock().await;
                                            if let Some(t) = guard.iter_mut().find(|x| x.id == t_id)
                                            {
                                                if t.status == TaskStatus::Running {
                                                    t.status_text = status_msg;
                                                    Some(t.clone())
                                                } else {
                                                    None
                                                }
                                            } else {
                                                None
                                            }
                                        };
                                        if let Some(t) = snap {
                                            let _ = ap.emit("task:updated", &t);
                                        }
                                    });
                                });
                            let shared_sub = shared_for_group.clone();
                            let tid_sub = tid_for_group.clone();
                            let proxy_for_sub = client.clone();
                            let cancel_flag_sub = cancel_flag_for_group.clone();
                            let on_submitted: providers::comfyui::PromptSubmittedCallback =
                                Arc::new(move |base_u, api_k, pid| {
                                    let sh = shared_sub.clone();
                                    let t_id = tid_sub.clone();
                                    let proxy_client = proxy_for_sub.clone();
                                    let task_cancel_flag = cancel_flag_sub.clone();
                                    let should_interrupt = {
                                        let mut tracker =
                                            sh.comfy_runs.lock().unwrap_or_else(|e| e.into_inner());
                                        task_cancel_flag.load(Ordering::Acquire)
                                            || tracker.register_run(
                                                &t_id,
                                                (base_u.clone(), api_k.clone(), pid.clone()),
                                            )
                                    };
                                    if should_interrupt {
                                        tokio::spawn(async move {
                                            providers::interrupt_comfyui_run(
                                                &base_u,
                                                &api_k,
                                                &pid,
                                                Some(proxy_client),
                                            )
                                            .await;
                                        });
                                    }
                                });
                            providers::generate_comfyui(
                                &client,
                                proxy_active,
                                &profile,
                                &wf_item,
                                &group_req,
                                primary,
                                references,
                                mask_png_for_group,
                                Some(on_progress),
                                Some(on_submitted),
                            )
                            .await
                        }
                        None => Err(anyhow::anyhow!(
                            "未找到 ComfyUI 工作流「{}」，请检查是否已被删除",
                            model
                        )),
                    }
                } else {
                    providers::generate_images(
                        &client,
                        &profile,
                        &group_req,
                        images,
                        mask_png_for_group.as_deref(),
                    )
                    .await
                };
                (indices, model, provider_name, res)
            });
        }

        let mut slot_results: Vec<Option<GeneratedImage>> = (0..slot_count).map(|_| None).collect();
        let mut errors: Vec<String> = Vec::new();
        let mut placed_ok = false;
        let mut placed_layer_id: Option<i64> = None;
        let mut auto_place_image_id: Option<String> = None;
        let mut auto_place_attempted = false;

        // 流式逐张出图：每回来一批就立即异步落盘并通过轻量 cbimg URL 推送前端，
        // 开启自动回贴时首张到位立即回贴，不必苦等最慢的模型！
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((indices, model, provider_name, Ok(decoded_list))) => {
                    let expected = indices.len();
                    let returned = decoded_list.len();
                    let mut newly_arrived: Vec<(usize, GeneratedImage)> = Vec::new();

                    for (idx, dec) in indices.into_iter().zip(decoded_list) {
                        if idx >= slot_results.len() {
                            continue;
                        }
                        let img_id = format!("gen_{}", Uuid::new_v4().simple());
                        let st_save = shared.storage.clone();
                        let save_id = img_id.clone();
                        let png_bytes = dec.png_bytes;
                        let saved_ok = tokio::task::spawn_blocking(move || {
                            st_save.save_png(&save_id, &png_bytes).is_ok()
                        })
                        .await
                        .unwrap_or(false);
                        if saved_ok {
                            let full_url = AppStorage::image_protocol_url(&img_id, None);
                            let thumb_url = AppStorage::image_protocol_url(&img_id, Some(360));
                            newly_arrived.push((
                                idx,
                                GeneratedImage {
                                    id: img_id,
                                    width: dec.width,
                                    height: dec.height,
                                    preview_data_url: full_url,
                                    thumb_data_url: thumb_url,
                                    model: model.clone(),
                                    provider_name: provider_name.clone(),
                                },
                            ));
                        }
                    }

                    for (idx, gimg) in newly_arrived {
                        if auto_place_image_id.is_none() {
                            auto_place_image_id = Some(gimg.id.clone());
                        }
                        slot_results[idx] = Some(gimg);
                    }
                    if returned < expected {
                        errors.push(format!(
                            "{}：返回图片数量不足 ({}/{})",
                            model, returned, expected
                        ));
                    }

                    // 首张到位即刻执行自动回贴（多图模式下不等其余慢模型）
                    if req.auto_place && !auto_place_attempted {
                        if let Some(ref first_id) = auto_place_image_id {
                            auto_place_attempted = true;
                            let first_model = slot_results
                                .iter()
                                .flatten()
                                .next()
                                .map(|r| r.model.clone())
                                .unwrap_or_else(|| "AI".to_string());
                            let layer_name = format!("AI · {}", first_model);
                            match shared
                                .bridge
                                .call_ps(
                                    "place_image",
                                    json!({
                                        "imageId": first_id,
                                        "layerName": layer_name,
                                        "fitMode": req.fit_mode,
                                        "bounds": req.capture_bounds,
                                        "expectedDocId": req.capture_doc_id,
                                        "applyMask": auto_place_apply_mask,
                                        "maskFeatherPx": effective_mask_feather_px,
                                        "maskImageId": req.mask_image_id,
                                        "selectionBounds": req.selection_bounds,
                                    }),
                                    30,
                                )
                                .await
                            {
                                Ok(res) => {
                                    placed_ok = true;
                                    placed_layer_id = res.get("layerId").and_then(|v| v.as_i64());
                                    let verify = format_place_verify(&res);
                                    logger::ok(
                                        "自动回贴 PS 完成",
                                        Some(&if verify.is_empty() {
                                            format!(
                                                "task={} · image={} · fit={}",
                                                tid, first_id, req.fit_mode
                                            )
                                        } else {
                                            format!(
                                                "task={} · image={} · fit={} · {}",
                                                tid, first_id, req.fit_mode, verify
                                            )
                                        }),
                                    );
                                }
                                Err(e) => {
                                    logger::error(
                                        "自动回贴 PS 失败",
                                        Some(&format!(
                                            "task={} · image={} · fit={} · {}",
                                            tid, first_id, req.fit_mode, e
                                        )),
                                    );
                                }
                            }
                        }
                    }

                    // 多图未全部完成前，实时推送已到达的结果到前端画廊（首图延迟砍半）
                    let partial_results: Vec<GeneratedImage> =
                        slot_results.iter().flatten().cloned().collect();
                    if !partial_results.is_empty() && partial_results.len() < slot_count {
                        let partial_opt = {
                            let mut guard = shared.tasks.lock().await;
                            if let Some(t) = guard.iter_mut().find(|x| x.id == tid) {
                                t.results = partial_results.clone();
                                t.placed = placed_ok;
                                t.placed_layer_id = placed_layer_id;
                                t.status_text = format!(
                                    "已出图 {}/{} 张，其余生成中...",
                                    partial_results.len(),
                                    slot_count
                                );
                                Some(t.clone())
                            } else {
                                None
                            }
                        };
                        if let Some(pt) = partial_opt {
                            let _ = app_clone.emit("task:updated", &pt);
                        }
                    }
                }
                Ok((_, model, _, Err(e))) => {
                    errors.push(format!("{}：{}", model, e));
                }
                Err(join_err) => {
                    errors.push(format!("生成任务异常：{}", join_err));
                }
            }
        }
        let elapsed = started.elapsed().as_millis() as u64;
        let mut updated_task: Option<GenerationTask> = None;
        let results: Vec<GeneratedImage> = slot_results.into_iter().flatten().collect();

        if results.is_empty() {
            let err_text = if errors.is_empty() {
                "生成失败：未返回图片".to_string()
            } else {
                errors.join("\n")
            };
            logger::error(
                "生成失败",
                Some(&format!(
                    "task={} · 耗时={:.1}s · {}",
                    tid,
                    elapsed as f64 / 1000.0,
                    err_text.replace('\n', " | ")
                )),
            );
            let hist_snap = {
                let mut guard = shared.tasks.lock().await;
                if let Some(t) = guard.iter_mut().find(|x| x.id == tid) {
                    t.status = TaskStatus::Failed;
                    t.status_text = "生成失败".to_string();
                    t.error = Some(err_text);
                    t.duration_ms = Some(elapsed);
                    updated_task = Some(t.clone());
                }
                guard.clone()
            };
            let st_save = shared.storage.clone();
            let _ = tokio::task::spawn_blocking(move || st_save.save_history(&hist_snap)).await;
        } else {
            let status_text = if placed_ok {
                if errors.is_empty() {
                    format!("已生成并回贴 PS ({:.1}s)", elapsed as f64 / 1000.0)
                } else {
                    format!(
                        "已生成并回贴 PS（部分失败 · {:.1}s）",
                        elapsed as f64 / 1000.0
                    )
                }
            } else if req.auto_place && auto_place_attempted {
                format!("已生成（自动回贴失败 · {:.1}s）", elapsed as f64 / 1000.0)
            } else if errors.is_empty() {
                format!(
                    "生成完成 ({} 张 · {:.1}s)",
                    results.len(),
                    elapsed as f64 / 1000.0
                )
            } else {
                format!(
                    "部分完成 ({}/{} 张 · {:.1}s)",
                    results.len(),
                    slot_count,
                    elapsed as f64 / 1000.0
                )
            };

            let hist_snap = {
                let mut guard = shared.tasks.lock().await;
                if let Some(t) = guard.iter_mut().find(|x| x.id == tid) {
                    t.status = TaskStatus::Succeeded;
                    t.status_text = status_text;
                    t.results = results;
                    t.placed = placed_ok;
                    t.placed_layer_id = placed_layer_id;
                    t.duration_ms = Some(elapsed);
                    t.error = if errors.is_empty() {
                        None
                    } else {
                        Some(errors.join("\n"))
                    };
                    updated_task = Some(t.clone());
                }
                guard.clone()
            };

            // 先立刻推送最终任务结果给 UI（0ms 延迟），再在后台阻塞线程池完成历史写盘与归档备份
            if let Some(ref t) = updated_task {
                let _ = app_clone.emit("task:updated", t);
            }

            let st_bg = shared.storage.clone();
            let final_task_bg = updated_task.clone();
            let first_id_bg = auto_place_image_id.clone();
            let backup_dir_bg = settings.backup_dir.clone();
            let save_ai_bg = settings.save_ai_images;
            let keep_placed_bg = settings.keep_placed_only;
            let keep_latest_bg = settings.keep_latest_only;
            let save_crop_bg = settings.save_selection_crop;
            let _ = tokio::task::spawn_blocking(move || {
                let _ = st_bg.save_history(&hist_snap);
                if save_ai_bg && !backup_dir_bg.trim().is_empty() {
                    if let Some(ref final_task) = final_task_bg {
                        if !keep_placed_bg {
                            for img in &final_task.results {
                                if let Err(e) = st_bg.backup_generated_image(
                                    &backup_dir_bg,
                                    final_task,
                                    &img.id,
                                    keep_latest_bg,
                                    save_crop_bg,
                                ) {
                                    logger::warn(
                                        "生成图写入备份目录失败",
                                        Some(&format!(
                                            "task={} · image={} · {}",
                                            final_task.id, img.id, e
                                        )),
                                    );
                                }
                            }
                        } else if placed_ok {
                            if let Some(ref first_id) = first_id_bg {
                                if let Err(e) = st_bg.backup_generated_image(
                                    &backup_dir_bg,
                                    final_task,
                                    first_id,
                                    keep_latest_bg,
                                    save_crop_bg,
                                ) {
                                    logger::warn(
                                        "回贴图写入备份目录失败",
                                        Some(&format!(
                                            "task={} · image={} · {}",
                                            final_task.id, first_id, e
                                        )),
                                    );
                                }
                            }
                        }
                    }
                }
            })
            .await;
        }
        if let Some(ref final_task) = updated_task {
            let dims_desc = if final_task.results.is_empty() {
                String::new()
            } else {
                let items: Vec<String> = final_task
                    .results
                    .iter()
                    .map(|r| format!("{}×{}", r.width, r.height))
                    .collect();
                format!(" · 实际像素=[{}]", items.join(", "))
            };
            let detail = format!(
                "task={} · 状态={} · 结果={}张{} · 已回贴={} · 耗时={:.1}s · {}",
                final_task.id,
                final_task.status_text,
                final_task.results.len(),
                dims_desc,
                final_task.placed,
                elapsed as f64 / 1000.0,
                final_task.error.as_deref().unwrap_or("无错误")
            );
            if final_task.error.is_some() {
                logger::warn("生成结束（含失败明细）", Some(&detail));
            } else {
                logger::ok("生成结束", Some(&detail));
            }
        }

        shared.running_handles.lock().await.remove(&tid);
        shared
            .comfy_runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove_task(&tid);
        if let Some(t) = updated_task {
            if t.status != TaskStatus::Succeeded {
                let _ = app_clone.emit("task:updated", &t);
            }
        }
    });

    state.running_handles.lock().await.insert(task_id, handle);

    Ok(task)
}

#[tauri::command]
async fn cancel_task(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    task_id: String,
) -> Result<(), String> {
    let comfy_runs = abort_task_and_take_comfy_runs(state.inner(), &task_id).await;
    interrupt_comfy_runs(state.inner(), comfy_runs).await;
    let mut updated = None;
    {
        let mut guard = state.tasks.lock().await;
        if let Some(t) = guard.iter_mut().find(|x| x.id == task_id) {
            if t.status == TaskStatus::Running || t.status == TaskStatus::Pending {
                t.status = TaskStatus::Cancelled;
                t.status_text = "已取消".to_string();
                updated = Some(t.clone());
            }
        }
        let _ = state.storage.save_history(&guard);
    }
    if let Some(t) = updated {
        let _ = app.emit("task:updated", &t);
    }
    Ok(())
}

#[tauri::command]
async fn snap_to_photoshop(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
) -> Result<(), String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不可用".to_string())?;
    let keep_topmost = state.settings.read().await.dock_mode != DockMode::Normal;
    #[cfg(windows)]
    {
        let hwnd = win.hwnd().map_err(|e| e.to_string())?;
        win32_dock::snap_to_photoshop(hwnd.0 as isize, keep_topmost)?;
    }
    #[cfg(not(windows))]
    {
        let _ = (win, keep_topmost);
    }
    Ok(())
}

/// 记录当前伴侣窗口相对于 PS 窗口的比例锚点，并开启「锁定位置按比例跟随 PS」
#[tauri::command]
async fn lock_ps_position(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
) -> Result<AppSettings, String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不可用".to_string())?;
    #[cfg(windows)]
    let anchor = {
        let hwnd = win.hwnd().map_err(|e| e.to_string())?;
        win32_dock::compute_relative_anchor(hwnd.0 as isize)?
    };
    #[cfg(not(windows))]
    let anchor = {
        let _ = win;
        return Err("仅 Windows 支持相对位置锁定跟随".to_string());
    };

    let mut next = state.settings.read().await.clone();
    next.follow_ps_anchor = true;
    next.auto_snap_ps = false;
    next.follow_anchor = Some(anchor.clone());
    state
        .storage
        .save_settings(&next)
        .map_err(|e| e.to_string())?;
    *state.settings.write().await = next.clone();
    logger::ok(
        "已锁定相对位置跟随 PS",
        Some(&format!(
            "x={:.1}% · y={:.1}% · w={:.1}% · h={:.1}%",
            anchor.rx * 100.0,
            anchor.ry * 100.0,
            anchor.rw * 100.0,
            anchor.rh * 100.0
        )),
    );
    Ok(next)
}

#[tauri::command]
async fn unlock_ps_position(state: State<'_, Arc<SharedState>>) -> Result<AppSettings, String> {
    let mut next = state.settings.read().await.clone();
    next.follow_ps_anchor = false;
    state
        .storage
        .save_settings(&next)
        .map_err(|e| e.to_string())?;
    *state.settings.write().await = next.clone();
    logger::info("已解除 PS 相对位置锁定", None);
    Ok(next)
}

#[tauri::command]
async fn focus_photoshop() -> Result<bool, String> {
    Ok(win32_dock::focus_photoshop())
}

#[tauri::command]
async fn list_photoshop_installations(
    state: State<'_, Arc<SharedState>>,
) -> Result<Vec<PhotoshopInstallation>, String> {
    let mut settings = state.settings.read().await.clone();
    let (list, migrated) = tokio::task::spawn_blocking(move || {
        let migrated = ps_launcher::resolve_migrated_preferred_path(&settings);
        if let Some(ref next_pref) = migrated {
            settings.preferred_ps_path = next_pref.clone();
        }
        (ps_launcher::list_installations(&settings), migrated)
    })
    .await
    .map_err(|e| format!("扫描 Photoshop 失败：{}", e))?;

    if let Some(next_pref) = migrated {
        let mut guard = state.settings.write().await;
        guard.preferred_ps_path = next_pref;
        let _ = state.storage.save_settings(&guard);
    }
    Ok(list)
}

#[tauri::command]
async fn launch_photoshop(
    state: State<'_, Arc<SharedState>>,
    path: Option<String>,
    force_new: Option<bool>,
) -> Result<LaunchPsResult, String> {
    let settings = state.settings.read().await.clone();
    let explicit = path.unwrap_or_default();
    let force = force_new.unwrap_or(false);
    let res = match tokio::task::spawn_blocking(move || -> Result<LaunchPsResult, String> {
        let target = if !explicit.trim().is_empty() {
            explicit
        } else if !settings.preferred_ps_path.trim().is_empty() {
            settings.preferred_ps_path.clone()
        } else {
            let list = ps_launcher::list_installations(&settings);
            list.into_iter().next().map(|x| x.path).ok_or_else(|| {
                "未自动检测到 Photoshop，请手动选择启动程序（.exe / .lnk / .bat）".to_string()
            })?
        };
        ps_launcher::launch_photoshop(&target, force).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("启动任务执行失败：{}", e))?
    {
        Ok(r) => r,
        Err(err) => {
            logger::error("启动 Photoshop 失败", Some(&err));
            return Err(err);
        }
    };

    if res.status == "focused" {
        logger::info("Photoshop 已在运行，已唤起窗口", Some(&res.label));
    } else {
        logger::ok(&format!("已启动 {}", res.label), Some(&res.path));
    }
    Ok(res)
}

#[tauri::command]
fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
async fn check_update(
    webview: tauri::Webview,
    source: Option<String>,
    silent: Option<bool>,
    state: State<'_, Arc<SharedState>>,
) -> Result<Option<updater::UpdateMetadata>, String> {
    let raw_source = match source {
        Some(s) if !s.trim().is_empty() => s,
        _ => state.settings.read().await.update_source.clone(),
    };
    let is_silent = silent.unwrap_or(false);
    let parsed = updater::UpdateSource::parse(&raw_source);
    if !is_silent {
        logger::info("开始检查软件更新", Some(parsed.label()));
    }
    let res = updater::check(webview, parsed).await;
    // 记录上次检查时间
    {
        let mut guard = state.settings.write().await;
        guard.last_update_check_at = Some(Utc::now().to_rfc3339());
        let _ = state.storage.save_settings(&guard);
    }
    match &res {
        Ok(Some(meta)) => {
            logger::ok(
                "发现新版本",
                Some(&format!(
                    "v{} → v{} · {}",
                    meta.current_version,
                    meta.version,
                    parsed.label()
                )),
            );
        }
        Ok(None) => {
            if !is_silent {
                logger::info("当前已是最新版本", Some(parsed.label()));
            }
        }
        Err(e) => {
            logger::warn(
                "检查软件更新失败",
                Some(&format!("{} · {}", parsed.label(), e)),
            );
        }
    }
    res
}

/// 上游生图模型普遍要求输入图片短边 >= 240px。选区很小时等比放大到 384px（最多 4 倍），
/// 避免因为「resolution must be at least 240x240」这类错误直接失败。
fn upscale_if_too_small(bytes: &[u8]) -> Option<Vec<u8>> {
    const MIN_EDGE: u32 = 384;
    let img = image::load_from_memory(bytes).ok()?;
    let short = img.width().min(img.height());
    if short == 0 || short >= MIN_EDGE {
        return None;
    }
    let scale = (MIN_EDGE as f64 / short as f64).min(4.0);
    let width = ((img.width() as f64 * scale).round() as u32).max(1);
    let height = ((img.height() as f64 * scale).round() as u32).max(1);
    let resized = img.resize_exact(width, height, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::new();
    resized
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .ok()?;
    Some(out)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if !win32_dock::acquire_single_instance() {
        return;
    }
    let storage = AppStorage::new().expect("Failed to initialize local storage");
    let mut settings = storage.load_settings();
    let migrated_backup_files = storage.migrate_legacy_backup_dir(&mut settings);
    storage.set_backup_dir(&settings.backup_dir);
    logger::set_dir(storage.data_root().join("logs"));
    let startup_log_detail = format!(
        "版本 {} · 软件数据目录 {} · 图片保存目录 {} · 桥接端口 {} · 上传上限 {}MB{}",
        env!("CARGO_PKG_VERSION"),
        storage.data_root().display(),
        settings.backup_dir,
        settings.bridge_port,
        settings.capture_upload_limit_mb,
        if migrated_backup_files > 0 {
            format!(" · 已迁移旧图片 {} 个", migrated_backup_files)
        } else {
            String::new()
        }
    );
    let presets = storage.load_presets();
    let prompt_history = storage.load_prompt_history();
    let history = storage.load_history();
    let port = settings.bridge_port;

    let bridge = PsBridgeHub::new(port, storage.clone(), capture_upload_limit_bytes(&settings));
    let http_pool = net_proxy::DynamicHttpPool::new(&settings);
    let init_proxy = net_proxy::resolve_proxy_status(&settings.proxy_mode, &settings.proxy_url);
    let init_proxy_desc = format!(
        "{} ({})",
        init_proxy.source,
        init_proxy.effective_proxy.as_deref().unwrap_or("直连")
    );

    let dock_notify = Arc::new(tokio::sync::Notify::new());
    let storage_for_protocol = storage.clone();
    let storage_for_bg_maint = storage.clone();
    let history_for_bg_maint = history.clone();
    let backup_dir_for_bg_maint = settings.backup_dir.clone();
    let auto_cleanup_enabled_bg = settings.auto_cleanup_enabled;
    let auto_cleanup_days_bg = settings.auto_cleanup_days;

    let shared = Arc::new(SharedState {
        storage,
        bridge: bridge.clone(),
        http_pool,
        settings: RwLock::new(settings),
        presets: RwLock::new(presets),
        prompt_history: Mutex::new(prompt_history),
        tasks: Mutex::new(history),
        running_handles: Mutex::new(HashMap::new()),
        comfy_runs: std::sync::Mutex::new(ComfyRunTracker::default()),
        backed_up_docs: Mutex::new(HashSet::new()),
        ps_window_found: RwLock::new(false),
    });

    let shared_for_setup = shared.clone();
    let dock_notify_for_win = dock_notify.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .register_asynchronous_uri_scheme_protocol("cbimg", move |_ctx, req, responder| {
            let storage = storage_for_protocol.clone();
            let uri = req.uri().to_string();
            tauri::async_runtime::spawn(async move {
                let parsed = url::Url::parse(&uri).ok();
                let raw_id = parsed
                    .as_ref()
                    .map(|u| u.path().trim_start_matches('/').to_string())
                    .unwrap_or_default();
                let max_width = parsed.as_ref().and_then(|u| {
                    u.query_pairs()
                        .find(|(k, _)| k == "w")
                        .and_then(|(_, v)| v.parse::<u32>().ok())
                });
                let result = tokio::task::spawn_blocking(move || {
                    storage.read_image_for_protocol(&raw_id, max_width)
                })
                .await;
                let resp = match result {
                    Ok(Ok((bytes, mime))) => tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", mime)
                        .header("Cache-Control", "public, max-age=31536000, immutable")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(bytes)
                        .unwrap_or_else(|_| {
                            tauri::http::Response::builder()
                                .status(500)
                                .body(Vec::new())
                                .unwrap()
                        }),
                    _ => tauri::http::Response::builder()
                        .status(404)
                        .header("Access-Control-Allow-Origin", "*")
                        .body(Vec::new())
                        .unwrap(),
                };
                responder.respond(resp);
            });
        })
        .on_window_event(move |_win, event| {
            if matches!(
                event,
                tauri::WindowEvent::Moved(_)
                    | tauri::WindowEvent::Resized(_)
                    | tauri::WindowEvent::Focused(_)
            ) {
                dock_notify_for_win.notify_one();
            }
        })
        .manage(shared)
        .setup(move |app| {
            logger::attach_app(app.handle().clone());
            logger::info(
                "软件启动",
                Some(&format!("{} · 网络={}", startup_log_detail, init_proxy_desc)),
            );
            if let Some(log_file) = logger::current_file() {
                logger::info("日志文件位置", Some(&log_file.to_string_lossy()));
            }
            // Start localhost bridge HTTP + WebSocket server
            let bridge_status_notify = bridge.status_notifier();
            tauri::async_runtime::spawn(async move {
                bridge.spawn_server().await.ok();
            });

            // 窗口首帧渲染完成后再异步执行旧图迁移、孤儿缓存清理、过期目录清理与静默同步桥接脚本
            let custom_uxp_for_sync = shared_for_setup.clone();
            tauri::async_runtime::spawn(async move {
                let manual_uxp = {
                    let s = custom_uxp_for_sync.settings.read().await;
                    let trimmed = s.custom_uxp_dir.trim().to_string();
                    if trimmed.is_empty() { None } else { Some(trimmed) }
                };
                let synced = tokio::task::spawn_blocking(move || {
                    plugin_install::sync_installed_plugin_if_idle(manual_uxp.as_deref())
                })
                .await
                .unwrap_or(false);
                if synced {
                    logger::info("已静默更新内置桥接插件脚本", Some("下次启动 Photoshop 自动生效"));
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                let _ = tokio::task::spawn_blocking(move || {
                    storage_for_bg_maint
                        .migrate_legacy_images(&history_for_bg_maint, &backup_dir_for_bg_maint);
                    let referenced = referenced_task_image_ids(&history_for_bg_maint);
                    storage_for_bg_maint.prune_images_except(&referenced);
                    if auto_cleanup_enabled_bg && !backup_dir_for_bg_maint.trim().is_empty() {
                        let favs: Vec<GenerationTask> = history_for_bg_maint
                            .iter()
                            .filter(|t| t.favorite)
                            .cloned()
                            .collect();
                        if let Ok(c) = storage_for_bg_maint.cleanup_expired_backups(
                            &backup_dir_for_bg_maint,
                            auto_cleanup_days_bg,
                            &favs,
                        ) {
                            if c.removed_folders > 0 || c.removed_files > 0 {
                                logger::ok(
                                    "自动清理过期备份",
                                    Some(&format!(
                                        "已自动清理超过 {} 天的备份：目录 {} 个、文件 {} 个（释放 {:.2} MB）",
                                        auto_cleanup_days_bg,
                                        c.removed_folders,
                                        c.removed_files,
                                        c.freed_bytes as f64 / (1024.0 * 1024.0)
                                    )),
                                );
                            }
                        }
                    }
                })
                .await;
            });

            // 事件驱动 Win32 窗口跟随（SetWinEventHook 60~144Hz 零延迟）+ 严格状态 Diff 推送（闲时 0 次前端重渲染）
            win32_dock::start_win_event_hook(dock_notify.clone());
            let app_handle = app.handle().clone();
            let state_clone = shared_for_setup.clone();
            tauri::async_runtime::spawn(async move {
                let mut tracker = win32_dock::DockSyncTracker::default();
                let mut pending_anchor_save: Option<Instant> = None;
                let mut fallback_ticks: u64 = 0;
                let mut last_emitted: Option<(bool, bool, Option<String>, models::PsDocSnapshot)> =
                    None;

                loop {
                    let wait_dur = if pending_anchor_save.is_some() {
                        Duration::from_millis(500)
                    } else if last_emitted.as_ref().map(|x| !x.0).unwrap_or(true) {
                        // 未连上桥接前缩短状态兜底间隔，避免 PS 刚启动时窗口探测迟滞
                        Duration::from_millis(1000)
                    } else {
                        Duration::from_millis(2500)
                    };
                    let woke_by_timeout = tokio::select! {
                        _ = dock_notify.notified() => false,
                        _ = bridge_status_notify.notified() => false,
                        _ = tokio::time::sleep(wait_dur) => true,
                    };
                    if woke_by_timeout {
                        fallback_ticks += 1;
                    }
                    // PS 未连接或每 2 个周期兜底 EnumWindows 一次，确保便携版/启动期 PS 窗口快速被感知
                    let not_connected = last_emitted.as_ref().map(|x| !x.0).unwrap_or(true);
                    let allow_full_enum = !woke_by_timeout || not_connected || (fallback_ticks % 2 == 1);

                    let (mode, auto_snap, follow_enabled, anchor) = {
                        let s = state_clone.settings.read().await;
                        (
                            s.dock_mode.clone(),
                            s.auto_snap_ps,
                            s.follow_ps_anchor,
                            s.follow_anchor.clone(),
                        )
                    };
                    let mut ps_found = false;
                    let mut dragged_anchor = None;
                    #[cfg(windows)]
                    if let Some(win) = app_handle.get_webview_window("main") {
                        if let Ok(hwnd) = win.hwnd() {
                            let (found, updated) = win32_dock::sync_dock_state(
                                hwnd.0 as isize,
                                &mode,
                                auto_snap,
                                follow_enabled,
                                anchor.as_ref(),
                                allow_full_enum,
                                &mut tracker,
                            );
                            ps_found = found;
                            dragged_anchor = updated;
                        }
                    } else {
                        ps_found = win32_dock::find_photoshop_window().is_some();
                    }
                    if let Some(new_anc) = dragged_anchor {
                        let mut s = state_clone.settings.write().await;
                        if s.follow_ps_anchor {
                            s.follow_anchor = Some(new_anc);
                            pending_anchor_save = Some(Instant::now());
                        }
                    } else if let Some(since) = pending_anchor_save {
                        if since.elapsed() >= Duration::from_millis(500) {
                            let snapshot = state_clone.settings.read().await.clone();
                            let st_bg = state_clone.storage.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                let _ = st_bg.save_settings(&snapshot);
                            })
                            .await;
                            pending_anchor_save = None;
                        }
                    }
                    *state_clone.ps_window_found.write().await = ps_found;

                    let st = state_clone.bridge.status(ps_found).await;
                    let sig = (
                        st.connected,
                        st.ps_window_found,
                        st.bind_error.clone(),
                        st.doc.clone(),
                    );
                    if last_emitted.as_ref() != Some(&sig) {
                        last_emitted = Some(sig);
                        let _ = app_handle.emit("ps:status", &st);
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            export_api_config,
            import_api_config,
            get_presets,
            save_presets,
            reset_default_presets,
            get_prompt_history,
            clear_prompt_history,
            delete_prompt_history_item,
            get_app_data_info,
            change_data_dir,
            open_data_dir,
            open_logs_dir,
            open_external_url,
            get_tasks,
            clear_history,
            delete_task,
            set_task_favorite,
            create_favorite_group,
            rename_favorite_group,
            delete_favorite_group,
            open_backup_dir,
            cleanup_expired_backups,
            open_task_folder,
            get_bridge_status,
            reset_bridge_connection,
            get_bridge_plugin_status,
            install_bridge_plugin,
            resolve_uxp_dir,
            capture_from_ps,
            get_capture_preview,
            get_image_preview,
            place_image_to_ps,
            get_proxy_status,
            fetch_provider_models,
            list_comfy_workflows,
            list_comfy_workflow_templates,
            fetch_comfy_catalog,
            inspect_comfy_workflow,
            inspect_comfy_workflow_file,
            inspect_comfy_workflow_content,
            save_comfy_workflow,
            delete_comfy_workflow,
            fetch_sd_webui_resources,
            query_provider_balance,
            polish_prompt,
            submit_generation,
            cancel_task,
            snap_to_photoshop,
            lock_ps_position,
            unlock_ps_position,
            focus_photoshop,
            list_photoshop_installations,
            launch_photoshop,
            get_app_version,
            check_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Canvas Bridge PS");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_empty_capture_ids_are_allowed_but_stale_ids_are_rejected() {
        assert_eq!(
            resolve_capture_image(None, |_| anyhow::bail!("should not read")),
            Ok(None)
        );
        assert_eq!(
            resolve_capture_image(Some("  "), |_| anyhow::bail!("should not read")),
            Ok(None)
        );
        let error = resolve_capture_image(Some("capture_expired"), |_| anyhow::bail!("not found"))
            .unwrap_err();
        assert_eq!(error, STALE_CAPTURE_MESSAGE);
        assert_eq!(
            resolve_capture_image(Some("capture_live"), |id| Ok(id.as_bytes().to_vec())).unwrap(),
            Some(b"capture_live".to_vec())
        );
    }

    fn dummy_task(id: &str, favorite: bool, status: TaskStatus) -> GenerationTask {
        GenerationTask {
            id: id.to_string(),
            created_at: String::new(),
            profile_name: String::new(),
            model: "test-model".to_string(),
            prompt: "test".to_string(),
            status,
            status_text: String::new(),
            error: None,
            results: vec![],
            capture_id: None,
            capture_bounds: None,
            capture_doc_id: None,
            source_name: None,
            selection_bounds: None,
            mask_image_id: None,
            profile_id: String::new(),
            slots: vec![],
            aspect_ratio: String::new(),
            resolution_tier: String::new(),
            count: 1,
            auto_place: false,
            fit_mode: "selection".to_string(),
            placed: false,
            placed_layer_id: None,
            duration_ms: None,
            favorite,
            favorite_group: if favorite {
                models::DEFAULT_FAVORITE_GROUP.to_string()
            } else {
                String::new()
            },
        }
    }

    #[test]
    fn test_mask_image_retention_and_cleanup() {
        let base = std::env::temp_dir().join(format!(
            "cb_mask_cleanup_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&base);
        let storage = AppStorage::from_root(base.clone());
        let png = AppStorage::encode_gray8_fast_png(2, 2, &[0, 255, 128, 64]).unwrap();
        storage.save_png("mask_keep", &png).unwrap();
        storage.save_png("mask_orphan", &png).unwrap();
        storage.save_png("cap_orphan", &png).unwrap();
        storage.save_png("mask_shared", &png).unwrap();

        let mut keep_task = dummy_task("task_keep", true, TaskStatus::Succeeded);
        keep_task.mask_image_id = Some("mask_keep".to_string());
        let mut removed_task = dummy_task("task_remove", false, TaskStatus::Succeeded);
        removed_task.capture_id = Some("cap_orphan".to_string());
        removed_task.mask_image_id = Some("mask_orphan".to_string());

        let referenced = referenced_task_image_ids(std::slice::from_ref(&keep_task));
        assert!(referenced.contains("mask_keep"));
        remove_unreferenced_task_images(
            &storage,
            std::slice::from_ref(&removed_task),
            &referenced,
        );
        assert!(storage.has_image("mask_keep"));
        assert!(!storage.has_image("mask_orphan"));
        assert!(!storage.has_image("cap_orphan"));

        // 被其他保留任务引用的 mask 不应被误删
        let mut shared_keep = dummy_task("task_shared_keep", true, TaskStatus::Succeeded);
        shared_keep.mask_image_id = Some("mask_shared".to_string());
        let mut shared_removed = dummy_task("task_shared_remove", false, TaskStatus::Succeeded);
        shared_removed.mask_image_id = Some("mask_shared".to_string());
        let referenced = referenced_task_image_ids(std::slice::from_ref(&shared_keep));
        remove_unreferenced_task_images(
            &storage,
            std::slice::from_ref(&shared_removed),
            &referenced,
        );
        assert!(storage.has_image("mask_shared"));

        // 启动孤儿缓存清理同样保留 mask_image_id
        let referenced_for_prune = referenced_task_image_ids(&[keep_task, shared_keep]);
        storage.prune_images_except(&referenced_for_prune);
        assert!(storage.has_image("mask_keep"));
        assert!(storage.has_image("mask_shared"));
        assert!(!storage.has_image("mask_orphan"));

        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn test_trim_history_preserving_favorites() {
        let mut tasks = vec![
            dummy_task("new1", false, TaskStatus::Succeeded),
            dummy_task("new2", false, TaskStatus::Succeeded),
            dummy_task("old_unstarred", false, TaskStatus::Succeeded),
            dummy_task("old_fav", true, TaskStatus::Succeeded),
            dummy_task("old_running", false, TaskStatus::Running),
        ];
        trim_history_preserving_favorites(&mut tasks, 2);
        let ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["new1", "new2", "old_fav", "old_running"]);
    }

    #[test]
    fn test_validate_external_url() {
        assert_eq!(
            validate_external_url(" https://tokeness.ai/ ").unwrap(),
            "https://tokeness.ai/"
        );
        assert!(validate_external_url("http://example.com/a?b=1").is_ok());
        assert!(validate_external_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("").is_err());
    }

    #[test]
    fn test_comfy_run_tracker_registration_race() {
        let run = || {
            (
                "http://127.0.0.1:8188".to_string(),
                String::new(),
                "pid-1".to_string(),
            )
        };
        let mut tracker = ComfyRunTracker::default();

        // 任务创建时生成独立 cancel_flag，并克隆给 on_submitted 闭包使用
        let flag = tracker.register_task("task_a");
        assert!(!flag.load(Ordering::Acquire));

        // 取消先于 on_submitted：cancel_task 置位 flag 并取走已登记 runs
        let cancelled_runs = tracker.cancel_task("task_a");
        assert!(cancelled_runs.is_empty());
        assert!(flag.load(Ordering::Acquire));
        assert!(tracker.register_run("task_a", run()));
        assert!(tracker.tasks.is_empty());

        // 重新注册任务后正常登记 run
        let flag2 = tracker.register_task("task_a");
        assert!(!flag2.load(Ordering::Acquire));
        assert!(!tracker.register_run("task_a", run()));
        assert_eq!(tracker.tasks.get("task_a").map(|e| e.runs.len()), Some(1));

        // 先注册后取消：cancel_task 设置 flag 并返回已登记 run
        let runs = tracker.cancel_task("task_a");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].2, "pid-1");
        assert!(flag2.load(Ordering::Acquire));
        assert!(!tracker.tasks.contains_key("task_a"));

        // 外层任务结束/清理只移除条目；已克隆的 flag 仍保持 true 供未收尾子任务判断
        let flag3 = tracker.register_task("task_b");
        tracker.cancel_task("task_b");
        tracker.remove_task("task_b");
        assert!(flag3.load(Ordering::Acquire));
        assert!(tracker.register_run("task_b", run())); // 条目已移除 => 立即中断
    }
}
