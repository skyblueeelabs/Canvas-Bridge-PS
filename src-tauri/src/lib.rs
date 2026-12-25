mod bridge;
mod models;
mod providers;
mod storage;
mod win32_dock;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::Utc;
use reqwest::Client;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::bridge::PsBridgeHub;
use crate::models::{
    AppSettings, BridgeStatus, CapturedImage, FetchModelsResult, GenerateRequest, GeneratedImage,
    GenerationTask, PromptPreset, ProviderProfile, SelectionBounds, TaskStatus,
};
use crate::storage::AppStorage;

struct SharedState {
    storage: AppStorage,
    bridge: PsBridgeHub,
    http: Client,
    settings: RwLock<AppSettings>,
    presets: RwLock<Vec<PromptPreset>>,
    tasks: Mutex<Vec<GenerationTask>>,
    running_handles: Mutex<HashMap<String, tokio::task::AbortHandle>>,
    ps_window_found: RwLock<bool>,
}

#[tauri::command]
async fn get_settings(state: State<'_, Arc<SharedState>>) -> Result<AppSettings, String> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
async fn save_settings(
    state: State<'_, Arc<SharedState>>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state
        .storage
        .save_settings(&settings)
        .map_err(|e| e.to_string())?;
    *state.settings.write().await = settings.clone();
    Ok(settings)
}

#[tauri::command]
async fn get_presets(state: State<'_, Arc<SharedState>>) -> Result<Vec<PromptPreset>, String> {
    Ok(state.presets.read().await.clone())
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

#[tauri::command]
async fn get_tasks(state: State<'_, Arc<SharedState>>) -> Result<Vec<GenerationTask>, String> {
    Ok(state.tasks.lock().await.clone())
}

#[tauri::command]
async fn clear_history(state: State<'_, Arc<SharedState>>) -> Result<(), String> {
    let mut guard = state.tasks.lock().await;
    guard.retain(|t| t.status == TaskStatus::Running || t.status == TaskStatus::Pending);
    let _ = state.storage.save_history(&guard);
    Ok(())
}

#[tauri::command]
async fn get_bridge_status(state: State<'_, Arc<SharedState>>) -> Result<BridgeStatus, String> {
    let ps_found = *state.ps_window_found.read().await;
    Ok(state.bridge.status(ps_found).await)
}

#[tauri::command]
async fn capture_from_ps(
    state: State<'_, Arc<SharedState>>,
    mode: String,
    max_edge: Option<u32>,
) -> Result<CapturedImage, String> {
    let edge = match max_edge {
        Some(v) => v,
        None => state.settings.read().await.capture_max_edge,
    };
    let val = state
        .bridge
        .call_ps(
            "capture",
            json!({ "mode": mode, "maxEdge": edge }),
            25,
        )
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_value::<CapturedImage>(val).map_err(|e| format!("解析捕获结果失败: {}", e))
}

#[tauri::command]
async fn place_image_to_ps(
    state: State<'_, Arc<SharedState>>,
    image_id: String,
    layer_name: Option<String>,
    fit_mode: Option<String>,
    bounds: Option<SelectionBounds>,
    task_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let default_fit = state.settings.read().await.default_fit_mode.clone();
    let return_focus = state.settings.read().await.return_focus_to_ps;
    let res = state
        .bridge
        .call_ps(
            "place_image",
            json!({
                "imageId": image_id,
                "layerName": layer_name.unwrap_or_else(|| "Canvas Bridge AI".to_string()),
                "fitMode": fit_mode.unwrap_or(default_fit),
                "bounds": bounds,
            }),
            30,
        )
        .await
        .map_err(|e| e.to_string())?;

    if let Some(tid) = task_id {
        let mut guard = state.tasks.lock().await;
        if let Some(t) = guard.iter_mut().find(|x| x.id == tid) {
            t.placed = true;
        }
        let _ = state.storage.save_history(&guard);
    }

    if return_focus {
        let _ = win32_dock::focus_photoshop();
    }

    Ok(res)
}

#[tauri::command]
async fn fetch_provider_models(
    state: State<'_, Arc<SharedState>>,
    profile: ProviderProfile,
) -> Result<FetchModelsResult, String> {
    providers::fetch_models(&state.http, &profile)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn submit_generation(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    req: GenerateRequest,
) -> Result<GenerationTask, String> {
    let settings = state.settings.read().await.clone();
    let profile = settings
        .profiles
        .iter()
        .find(|p| p.id == req.profile_id)
        .cloned()
        .ok_or_else(|| "未找到对应的 AI 渠道配置".to_string())?;

    if req.prompt.trim().is_empty() {
        return Err("请先输入提示词".to_string());
    }

    let task_id = format!("task_{}", Uuid::new_v4().simple());
    let chosen_model = if !req.model.trim().is_empty() {
        req.model.trim().to_string()
    } else {
        profile.default_model.clone()
    };

    let task = GenerationTask {
        id: task_id.clone(),
        created_at: Utc::now().to_rfc3339(),
        profile_name: profile.name.clone(),
        model: chosen_model.clone(),
        prompt: req.prompt.clone(),
        status: TaskStatus::Running,
        status_text: "正在调用模型生成...".to_string(),
        error: None,
        results: vec![],
        capture_id: req.capture_id.clone(),
        capture_bounds: req.capture_bounds.clone(),
        fit_mode: req.fit_mode.clone(),
        placed: false,
        duration_ms: None,
    };

    {
        let mut guard = state.tasks.lock().await;
        guard.insert(0, task.clone());
        guard.truncate(40);
        let _ = state.storage.save_history(&guard);
    }
    let _ = app.emit("task:updated", &task);

    if settings.return_focus_to_ps {
        let _ = win32_dock::focus_photoshop();
    }

    let shared = state.inner().clone();
    let app_clone = app.clone();
    let tid = task_id.clone();

    let handle = tokio::spawn(async move {
        let started = Instant::now();
        let mut input_images: Vec<(String, String, Vec<u8>)> = Vec::new();

        if let Some(ref cid) = req.capture_id {
            if let Ok(bytes) = shared.storage.read_png(cid) {
                input_images.push(("canvas.png".to_string(), "image/png".to_string(), bytes));
            }
        }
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
                input_images.push((name, mime, bytes));
            }
        }

        let gen_res = providers::generate_images(&shared.http, &profile, &req, input_images).await;
        let elapsed = started.elapsed().as_millis() as u64;

        let mut updated_task: Option<GenerationTask> = None;
        let mut auto_place_image_id: Option<String> = None;

        match gen_res {
            Ok(decoded_list) => {
                let mut results = Vec::new();
                for decoded in decoded_list {
                    let img_id = format!("gen_{}", Uuid::new_v4().simple());
                    if shared.storage.save_png(&img_id, &decoded.png_bytes).is_ok() {
                        let preview = AppStorage::make_preview_data_url(&decoded.png_bytes);
                        if auto_place_image_id.is_none() {
                            auto_place_image_id = Some(img_id.clone());
                        }
                        results.push(GeneratedImage {
                            id: img_id,
                            width: decoded.width,
                            height: decoded.height,
                            preview_data_url: preview,
                        });
                    }
                }

                let mut placed_ok = false;
                let mut status_text = format!("生成完成 ({} 张 · {:.1}s)", results.len(), elapsed as f64 / 1000.0);

                if req.auto_place {
                    if let Some(ref first_id) = auto_place_image_id {
                        let layer_name = format!("AI · {}", chosen_model);
                        match shared
                            .bridge
                            .call_ps(
                                "place_image",
                                json!({
                                    "imageId": first_id,
                                    "layerName": layer_name,
                                    "fitMode": req.fit_mode,
                                    "bounds": req.capture_bounds,
                                }),
                                30,
                            )
                            .await
                        {
                            Ok(_) => {
                                placed_ok = true;
                                status_text = format!("已生成并回贴 PS ({:.1}s)", elapsed as f64 / 1000.0);
                            }
                            Err(e) => {
                                status_text = format!("已生成（自动回贴失败：{}）", e);
                            }
                        }
                    }
                }

                let mut guard = shared.tasks.lock().await;
                if let Some(t) = guard.iter_mut().find(|x| x.id == tid) {
                    t.status = TaskStatus::Succeeded;
                    t.status_text = status_text;
                    t.results = results;
                    t.placed = placed_ok;
                    t.duration_ms = Some(elapsed);
                    updated_task = Some(t.clone());
                }
                let _ = shared.storage.save_history(&guard);
            }
            Err(err) => {
                let mut guard = shared.tasks.lock().await;
                if let Some(t) = guard.iter_mut().find(|x| x.id == tid) {
                    t.status = TaskStatus::Failed;
                    t.status_text = "生成失败".to_string();
                    t.error = Some(err.to_string());
                    t.duration_ms = Some(elapsed);
                    updated_task = Some(t.clone());
                }
                let _ = shared.storage.save_history(&guard);
            }
        }

        shared.running_handles.lock().await.remove(&tid);
        if let Some(t) = updated_task {
            let _ = app_clone.emit("task:updated", &t);
        }
    });

    state
        .running_handles
        .lock()
        .await
        .insert(task_id, handle.abort_handle());

    Ok(task)
}

#[tauri::command]
async fn cancel_task(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    task_id: String,
) -> Result<(), String> {
    if let Some(abort) = state.running_handles.lock().await.remove(&task_id) {
        abort.abort();
    }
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
async fn snap_to_photoshop(app: AppHandle) -> Result<(), String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不可用".to_string())?;
    #[cfg(windows)]
    {
        let hwnd = win.hwnd().map_err(|e| e.to_string())?;
        win32_dock::snap_to_photoshop(hwnd.0 as isize)?;
    }
    Ok(())
}

#[tauri::command]
async fn focus_photoshop() -> Result<bool, String> {
    Ok(win32_dock::focus_photoshop())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let storage = AppStorage::new().expect("Failed to initialize local storage");
    let settings = storage.load_settings();
    let presets = storage.load_presets();
    let history = storage.load_history();
    let port = settings.bridge_port;

    let bridge = PsBridgeHub::new(port, storage.clone());
    let http = Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .expect("Failed to build HTTP client");

    let shared = Arc::new(SharedState {
        storage,
        bridge: bridge.clone(),
        http,
        settings: RwLock::new(settings),
        presets: RwLock::new(presets),
        tasks: Mutex::new(history),
        running_handles: Mutex::new(HashMap::new()),
        ps_window_found: RwLock::new(false),
    });

    let shared_for_setup = shared.clone();

    tauri::Builder::default()
        .manage(shared)
        .setup(move |app| {
            // Start localhost bridge HTTP server
            tauri::async_runtime::spawn(async move {
                bridge.spawn_server().await.ok();
            });

            // Start Win32 smart PS-top & status watcher loop
            let app_handle = app.handle().clone();
            let state_clone = shared_for_setup.clone();
            tauri::async_runtime::spawn(async move {
                let mut last_rect = None;
                let mut last_topmost = None;
                let mut tick: u64 = 0;
                loop {
                    tokio::time::sleep(Duration::from_millis(180)).await;
                    tick += 1;
                    let (mode, auto_snap) = {
                        let s = state_clone.settings.read().await;
                        (s.dock_mode.clone(), s.auto_snap_ps)
                    };
                    let mut ps_found = win32_dock::find_photoshop_window().is_some();
                    #[cfg(windows)]
                    if let Some(win) = app_handle.get_webview_window("main") {
                        if let Ok(hwnd) = win.hwnd() {
                            ps_found = win32_dock::sync_dock_state(
                                hwnd.0 as isize,
                                &mode,
                                auto_snap,
                                &mut last_rect,
                                &mut last_topmost,
                            );
                        }
                    }
                    *state_clone.ps_window_found.write().await = ps_found;

                    if tick % 8 == 0 {
                        let st = state_clone.bridge.status(ps_found).await;
                        let _ = app_handle.emit("ps:status", &st);
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            get_presets,
            save_presets,
            get_tasks,
            clear_history,
            get_bridge_status,
            capture_from_ps,
            place_image_to_ps,
            fetch_provider_models,
            submit_generation,
            cancel_task,
            snap_to_photoshop,
            focus_photoshop,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Canvas Bridge PS");
}
