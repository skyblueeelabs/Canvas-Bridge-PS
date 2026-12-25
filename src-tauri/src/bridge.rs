use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use image::{ImageBuffer, ImageFormat, Rgb, Rgba};
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, Mutex, Notify};
use uuid::Uuid;

use crate::logger;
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
    doc_id: Option<String>,
}

struct BridgeInner {
    queue: VecDeque<OutgoingCommand>,
    pending: HashMap<String, oneshot::Sender<Result<serde_json::Value>>>,
    last_seen_ms: Option<i64>,
    doc: PsDocSnapshot,
    port: u16,
    bind_error: Option<String>,
}

#[derive(Clone)]
pub struct PsBridgeHub {
    inner: Arc<Mutex<BridgeInner>>,
    notify: Arc<Notify>,
    storage: AppStorage,
    max_upload_bytes: Arc<AtomicUsize>,
}

impl PsBridgeHub {
    pub fn new(port: u16, storage: AppStorage, max_upload_bytes: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BridgeInner {
                queue: VecDeque::new(),
                pending: HashMap::new(),
                last_seen_ms: None,
                doc: PsDocSnapshot::default(),
                port,
                bind_error: None,
            })),
            notify: Arc::new(Notify::new()),
            storage,
            max_upload_bytes: Arc::new(AtomicUsize::new(max_upload_bytes)),
        }
    }

    pub fn set_max_upload_bytes(&self, bytes: usize) {
        self.max_upload_bytes.store(bytes, Ordering::Relaxed);
    }

    pub fn max_upload_bytes(&self) -> usize {
        self.max_upload_bytes.load(Ordering::Relaxed)
    }

    /// 重置桥接状态：清空挂起/排队中的命令与过期的文档快照，并唤醒轮询端重新连接
    pub async fn reset(&self) {
        {
            let mut guard = self.inner.lock().await;
            guard.queue.clear();
            guard.pending.clear();
            guard.doc = PsDocSnapshot::default();
            guard.last_seen_ms = None;
        }
        self.notify.notify_waiters();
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
            bind_error: guard.bind_error.clone(),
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
                // 超时后必须同时摘除队列中的命令，否则 PS 下次轮询会执行一条无人等待的陈旧指令
                guard.queue.retain(|c| c.id != id);
                logger::warn(
                    "等待 Photoshop 响应超时",
                    Some(&format!("action={} · {}s · 已清理挂起命令", action, timeout_secs)),
                );
                Err(anyhow!("等待 Photoshop 响应超时（{}s）", timeout_secs))
            }
        }
    }

    pub fn spawn_server(self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let port = { self.inner.lock().await.port };
            let hub_for_err = self.clone();
            let app = Router::new()
                .route("/bridge/health", get(health_handler))
                .route("/bridge/poll", post(poll_handler))
                .route("/bridge/reply", post(reply_handler))
                // 整图原始像素体积较大：关闭 axum 默认 2MB 限制，改由处理器按设置中的上限校验
                .route(
                    "/bridge/upload-capture",
                    post(upload_capture_handler).layer(DefaultBodyLimit::disable()),
                )
                .route("/bridge/image/{id}", get(get_image_handler))
                .layer(middleware::from_fn(origin_guard))
                .with_state(self);

            let addr = format!("127.0.0.1:{}", port);
            match tokio::net::TcpListener::bind(&addr).await {
                Ok(listener) => {
                    hub_for_err.inner.lock().await.bind_error = None;
                    let _ = axum::serve(listener, app).await;
                }
                Err(err) => {
                    let msg = format!("本机桥接端口 {} 已被占用或无法监听：{}", addr, err);
                    hub_for_err.inner.lock().await.bind_error = Some(msg.clone());
                    eprintln!("[CanvasBridge] Failed to bind {}: {}", addr, err);
                    logger::error("本机桥接服务启动失败", Some(&msg));
                }
            }
        })
    }
}

fn is_allowed_origin(origin: &str) -> bool {
    let o = origin.trim().to_ascii_lowercase();
    if o.is_empty() || o == "null" {
        return true;
    }
    o == "tauri://localhost"
        || o == "http://tauri.localhost"
        || o == "https://tauri.localhost"
        || o == "http://127.0.0.1"
        || o.starts_with("http://127.0.0.1:")
        || o == "http://localhost"
        || o.starts_with("http://localhost:")
}

/// 拦截浏览器跨站请求，避免外部网页通过 localhost 访问桥接接口
async fn origin_guard(req: Request, next: Next) -> Response {
    if let Some(site) = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
    {
        if site.eq_ignore_ascii_case("cross-site") {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "Forbidden cross-site request" })),
            )
                .into_response();
        }
    }
    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if !is_allowed_origin(origin) {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "Forbidden origin" })),
            )
                .into_response();
        }
    }
    next.run(req).await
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
    let limit_bytes = hub.max_upload_bytes();
    if body.len() > limit_bytes {
        let limit_mb = limit_bytes / (1024 * 1024);
        let body_mb = body.len() as f64 / (1024.0 * 1024.0);
        logger::warn(
            "捕获上传被拒绝：超过上限",
            Some(&format!(
                "{}×{} · 原始像素 {:.1}MB · 上限 {}MB",
                q.width, q.height, body_mb, limit_mb
            )),
        );
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({
                "error": format!(
                    "整图像素数据过大（{:.1} MB），当前上限 {} MB。可在「设置 → Photoshop 置顶联动与捕获设置」中调高上传上限",
                    body_mb, limit_mb
                )
            })),
        )
            .into_response();
    }

    let w = q.width.max(1);
    let h = q.height.max(1);
    let ch = q.channels;
    let storage = hub.storage.clone();

    // 大图 PNG 编码与落盘放到阻塞线程，避免卡住异步运行时；同时返回轻量结果，
    // 不再把整张图的 base64 预览经 Photoshop 桥接再回传一遍
    let saved: Result<String> = match tokio::task::spawn_blocking(move || -> Result<String> {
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
        let png_bytes = cursor.into_inner();
        let capture_id = format!("cap_{}", Uuid::new_v4().simple());
        storage.save_png(&capture_id, png_bytes)?;
        Ok(capture_id)
    })
    .await
    {
        Ok(r) => r,
        Err(e) => Err(anyhow!("捕获编码任务异常: {}", e)),
    };

    let capture_id = match saved {
        Ok(id) => id,
        Err(e) => {
            logger::error(
                "捕获图编码或保存失败",
                Some(&format!("{}×{} · ch={} · {}", w, h, ch, e)),
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let parsed_doc_id = q
        .doc_id
        .as_deref()
        .and_then(|s| s.trim().parse::<i64>().ok());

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
        doc_id: parsed_doc_id,
        preview_data_url: String::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_origin_guard_allows_local_and_blocks_external() {
        assert!(is_allowed_origin(""));
        assert!(is_allowed_origin("null"));
        assert!(is_allowed_origin("tauri://localhost"));
        assert!(is_allowed_origin("http://127.0.0.1:1517"));
        assert!(is_allowed_origin("http://localhost:1517"));
        assert!(!is_allowed_origin("https://evil.example.com"));
        assert!(!is_allowed_origin("http://127.0.0.1.evil.com"));
    }
}
