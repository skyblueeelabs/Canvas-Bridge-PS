use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use image::{ImageBuffer, ImageFormat, Rgb, Rgba};
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, Mutex, Notify};
use tower_http::cors::CorsLayer;
use uuid::Uuid;

use crate::models::{BridgeStatus, CapturedImage, PsDocSnapshot, SelectionBounds};
use crate::storage::AppStorage;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OutgoingCommand {
    id: String,
    action: String,
    payload: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PollBody {
    doc: Option<PsDocSnapshot>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplyBody {
    id: String,
    ok: bool,
    data: Option<serde_json::Value>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadCaptureQuery {
    width: u32,
    height: u32,
    channels: u8,
    doc_width: u32,
    doc_height: u32,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    is_selection: String,
    doc_title: Option<String>,
}

struct BridgeInner {
    queue: VecDeque<OutgoingCommand>,
    pending: HashMap<String, oneshot::Sender<Result<serde_json::Value>>>,
    last_seen_ms: Option<i64>,
    doc: PsDocSnapshot,
    port: u16,
}

#[derive(Clone)]
pub struct PsBridgeHub {
    inner: Arc<Mutex<BridgeInner>>,
    notify: Arc<Notify>,
    storage: AppStorage,
}

impl PsBridgeHub {
    pub fn new(port: u16, storage: AppStorage) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BridgeInner {
                queue: VecDeque::new(),
                pending: HashMap::new(),
                last_seen_ms: None,
                doc: PsDocSnapshot::default(),
                port,
            })),
            notify: Arc::new(Notify::new()),
            storage,
        }
    }

    pub async fn status(&self, ps_window_found: bool) -> BridgeStatus {
        let guard = self.inner.lock().await;
        let now = Utc::now().timestamp_millis();
        let connected = guard
            .last_seen_ms
            .map(|t| now - t < 26_000)
            .unwrap_or(false);
        BridgeStatus {
            connected,
            port: guard.port,
            last_seen_ms: guard.last_seen_ms,
            doc: guard.doc.clone(),
            ps_window_found,
        }
    }

    pub async fn call_ps(
        &self,
        action: &str,
        payload: serde_json::Value,
        timeout_secs: u64,
    ) -> Result<serde_json::Value> {
        let id = Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = self.inner.lock().await;
            let now = Utc::now().timestamp_millis();
            let connected = guard
                .last_seen_ms
                .map(|t| now - t < 26_000)
                .unwrap_or(false);
            if !connected {
                return Err(anyhow!(
                    "未连接到 Photoshop 桥接插件。请确认 PS 已打开「增效工具 → Canvas Bridge 桥接器」面板。"
                ));
            }
            guard.pending.insert(id.clone(), tx);
            guard.queue.push_back(OutgoingCommand {
                id: id.clone(),
                action: action.to_string(),
                payload,
            });
        }
        self.notify.notify_one();

        match tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!("Photoshop 桥接通道意外中断")),
            Err(_) => {
                let mut guard = self.inner.lock().await;
                guard.pending.remove(&id);
                Err(anyhow!("等待 Photoshop 响应超时（{}s）", timeout_secs))
            }
        }
    }

    pub fn spawn_server(self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let port = { self.inner.lock().await.port };
            let app = Router::new()
                .route("/bridge/health", get(health_handler))
                .route("/bridge/poll", post(poll_handler))
                .route("/bridge/reply", post(reply_handler))
                .route("/bridge/upload-capture", post(upload_capture_handler))
                .route("/bridge/image/{id}", get(get_image_handler))
                .layer(CorsLayer::permissive())
                .with_state(self);

            let addr = format!("127.0.0.1:{}", port);
            match tokio::net::TcpListener::bind(&addr).await {
                Ok(listener) => {
                    let _ = axum::serve(listener, app).await;
                }
                Err(err) => {
                    eprintln!("[CanvasBridge] Failed to bind {}: {}", addr, err);
                }
            }
        })
    }
}

async fn health_handler() -> impl IntoResponse {
    Json(serde_json::json!({ "ok": true, "app": "Canvas Bridge PS" }))
}

async fn poll_handler(
    State(hub): State<PsBridgeHub>,
    Json(body): Json<PollBody>,
) -> impl IntoResponse {
    {
        let mut guard = hub.inner.lock().await;
        guard.last_seen_ms = Some(Utc::now().timestamp_millis());
        if let Some(doc) = body.doc {
            guard.doc = doc;
        }
        if let Some(cmd) = guard.queue.pop_front() {
            return Json(serde_json::to_value(cmd).unwrap_or_default());
        }
    }

    let _ = tokio::time::timeout(Duration::from_secs(18), hub.notify.notified()).await;

    let mut guard = hub.inner.lock().await;
    guard.last_seen_ms = Some(Utc::now().timestamp_millis());
    if let Some(cmd) = guard.queue.pop_front() {
        Json(serde_json::to_value(cmd).unwrap_or_default())
    } else {
        Json(serde_json::json!({ "idle": true }))
    }
}

async fn reply_handler(
    State(hub): State<PsBridgeHub>,
    Json(body): Json<ReplyBody>,
) -> impl IntoResponse {
    let tx = {
        let mut guard = hub.inner.lock().await;
        guard.last_seen_ms = Some(Utc::now().timestamp_millis());
        guard.pending.remove(&body.id)
    };
    if let Some(sender) = tx {
        let result = if body.ok {
            Ok(body.data.unwrap_or(serde_json::Value::Null))
        } else {
            Err(anyhow!(body
                .error
                .unwrap_or_else(|| "Photoshop 操作失败".to_string())))
        };
        let _ = sender.send(result);
    }
    Json(serde_json::json!({ "ok": true }))
}

async fn upload_capture_handler(
    State(hub): State<PsBridgeHub>,
    Query(q): Query<UploadCaptureQuery>,
    body: Bytes,
) -> impl IntoResponse {
    let w = q.width.max(1);
    let h = q.height.max(1);
    let ch = q.channels;

    let png_result: Result<Vec<u8>> = (|| {
        let mut png_buf = Vec::new();
        let mut cursor = Cursor::new(&mut png_buf);
        if ch == 4 {
            let expected = (w as usize) * (h as usize) * 4;
            if body.len() < expected {
                return Err(anyhow!(
                    "RGBA 像素长度不足: got {}, expected {}",
                    body.len(),
                    expected
                ));
            }
            let img: ImageBuffer<Rgba<u8>, _> =
                ImageBuffer::from_raw(w, h, body[..expected].to_vec())
                    .ok_or_else(|| anyhow!("无法构造 RGBA 图像"))?;
            img.write_to(&mut cursor, ImageFormat::Png)?;
        } else if ch == 3 {
            let expected = (w as usize) * (h as usize) * 3;
            if body.len() < expected {
                return Err(anyhow!(
                    "RGB 像素长度不足: got {}, expected {}",
                    body.len(),
                    expected
                ));
            }
            let img: ImageBuffer<Rgb<u8>, _> =
                ImageBuffer::from_raw(w, h, body[..expected].to_vec())
                    .ok_or_else(|| anyhow!("无法构造 RGB 图像"))?;
            img.write_to(&mut cursor, ImageFormat::Png)?;
        } else {
            return Err(anyhow!("暂不支持通道数: {}", ch));
        }
        Ok(png_buf)
    })();

    let png_bytes = match png_result {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let capture_id = format!("cap_{}", Uuid::new_v4().simple());
    if let Err(e) = hub.storage.save_png(&capture_id, &png_bytes) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    let preview_data_url = AppStorage::make_preview_data_url(&png_bytes);
    let captured = CapturedImage {
        id: capture_id,
        width: w,
        height: h,
        doc_width: q.doc_width,
        doc_height: q.doc_height,
        bounds: SelectionBounds {
            left: q.left,
            top: q.top,
            right: q.right,
            bottom: q.bottom,
            width: (q.right - q.left).max(1),
            height: (q.bottom - q.top).max(1),
        },
        is_selection: q.is_selection == "1",
        doc_title: q.doc_title.unwrap_or_else(|| "Untitled".to_string()),
        preview_data_url,
    };

    (StatusCode::OK, Json(captured)).into_response()
}

async fn get_image_handler(
    State(hub): State<PsBridgeHub>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match hub.storage.read_png(&id) {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/png")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
