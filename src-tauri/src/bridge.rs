use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, Mutex, Notify};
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
    #[serde(default)]
    initial: bool,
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
struct WsIncoming {
    #[serde(rename = "type")]
    msg_type: String,
    doc: Option<PsDocSnapshot>,
    id: Option<String>,
    ok: Option<bool>,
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
    #[serde(default)]
    sel_left: Option<i32>,
    #[serde(default)]
    sel_top: Option<i32>,
    #[serde(default)]
    sel_right: Option<i32>,
    #[serde(default)]
    sel_bottom: Option<i32>,
    #[serde(default)]
    context_padding_pct: Option<u32>,
    #[serde(default)]
    mask_image_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UploadMaskQuery {
    width: u32,
    height: u32,
    channels: u8,
}

#[derive(Debug, Deserialize)]
struct MaskRawQuery {
    w: u32,
    h: u32,
}

struct BridgeInner {
    queue: VecDeque<OutgoingCommand>,
    pending: HashMap<String, oneshot::Sender<Result<serde_json::Value>>>,
    ws_conn_id: u64,
    ws_tx: Option<mpsc::UnboundedSender<String>>,
    last_seen_ms: Option<i64>,
    /// 仅 HTTP 长轮询兜底通道使用的心跳时间戳；WebSocket 断开后不再被 26s 超时窗口拖住
    http_last_seen_ms: Option<i64>,
    doc: PsDocSnapshot,
    port: u16,
    bind_error: Option<String>,
}

static WS_CONN_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub struct PsBridgeHub {
    inner: Arc<Mutex<BridgeInner>>,
    notify: Arc<Notify>,
    status_notify: Arc<Notify>,
    storage: AppStorage,
    max_upload_bytes: Arc<AtomicUsize>,
}

impl PsBridgeHub {
    pub fn new(port: u16, storage: AppStorage, max_upload_bytes: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BridgeInner {
                queue: VecDeque::new(),
                pending: HashMap::new(),
                ws_conn_id: 0,
                ws_tx: None,
                last_seen_ms: None,
                http_last_seen_ms: None,
                doc: PsDocSnapshot::default(),
                port,
                bind_error: None,
            })),
            notify: Arc::new(Notify::new()),
            status_notify: Arc::new(Notify::new()),
            storage,
            max_upload_bytes: Arc::new(AtomicUsize::new(max_upload_bytes)),
        }
    }

    pub fn status_notifier(&self) -> Arc<Notify> {
        self.status_notify.clone()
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
            guard.ws_tx = None;
            guard.doc = PsDocSnapshot::default();
            guard.last_seen_ms = None;
            guard.http_last_seen_ms = None;
        }
        self.notify.notify_waiters();
        self.status_notify.notify_one();
    }

    pub async fn status(&self, ps_window_found: bool) -> BridgeStatus {
        let guard = self.inner.lock().await;
        let now = Utc::now().timestamp_millis();
        let ws_alive = guard
            .ws_tx
            .as_ref()
            .map(|tx| !tx.is_closed())
            .unwrap_or(false);
        let connected = ws_alive
            || guard
                .http_last_seen_ms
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
        let cmd = OutgoingCommand {
            id: id.clone(),
            action: action.to_string(),
            payload,
        };
        let mut pushed_via_ws = false;
        {
            let mut guard = self.inner.lock().await;
            let now = Utc::now().timestamp_millis();
            let ws_alive = guard
                .ws_tx
                .as_ref()
                .map(|c| !c.is_closed())
                .unwrap_or(false);
            let connected = ws_alive
                || guard
                    .http_last_seen_ms
                    .map(|t| now - t < 26_000)
                    .unwrap_or(false);
            if !connected {
                return Err(anyhow!(
                    "未连接到 Photoshop 桥接插件。请确认 PS 已打开「增效工具 → Canvas Bridge 桥接器」面板。"
                ));
            }
            guard.pending.insert(id.clone(), tx);
            if let Some(ref ws_sender) = guard.ws_tx {
                if let Ok(text) = serde_json::to_string(&cmd) {
                    if ws_sender.send(text).is_ok() {
                        pushed_via_ws = true;
                    }
                }
            }
            if !pushed_via_ws {
                guard.queue.push_back(cmd);
            }
        }
        if !pushed_via_ws {
            self.notify.notify_one();
        }

        match tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!("Photoshop 桥接通道意外中断")),
            Err(_) => {
                let mut guard = self.inner.lock().await;
                guard.pending.remove(&id);
                guard.queue.retain(|c| c.id != id);
                logger::warn(
                    "等待 Photoshop 响应超时",
                    Some(&format!(
                        "action={} · {}s · 已清理挂起命令",
                        action, timeout_secs
                    )),
                );
                Err(anyhow!("等待 Photoshop 响应超时（{}s）", timeout_secs))
            }
        }
    }

    pub fn spawn_server(self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let port = { self.inner.lock().await.port };
            let hub_for_err = self.clone();
            let app = build_bridge_router(self);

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

fn build_bridge_router(hub: PsBridgeHub) -> Router {
    Router::new()
        .route("/bridge/health", get(health_handler))
        .route("/bridge/ws", get(ws_handler))
        .route("/bridge/doc-event", post(doc_event_handler))
        .route("/bridge/poll", post(poll_handler))
        .route("/bridge/reply", post(reply_handler))
        // 整图原始像素体积较大：关闭 axum 默认 2MB 限制，改由处理器按设置中的上限校验
        .route(
            "/bridge/upload-capture",
            post(upload_capture_handler).layer(DefaultBodyLimit::disable()),
        )
        .route(
            "/bridge/upload-mask",
            post(upload_mask_handler).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/bridge/mask-raw/{id}", get(get_mask_raw_handler))
        .route("/bridge/image/{id}", get(get_image_handler))
        .layer(middleware::from_fn(origin_guard))
        .with_state(hub)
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
        || o.starts_with("uxp://")
        || o.starts_with("plugin://")
        || o.starts_with("file://")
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

async fn ws_handler(ws: WebSocketUpgrade, State(hub): State<PsBridgeHub>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws_socket(socket, hub))
}

async fn handle_ws_socket(mut socket: WebSocket, hub: PsBridgeHub) {
    let conn_id = WS_CONN_SEQ.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let (was_connected, queued): (bool, Vec<OutgoingCommand>) = {
        let mut guard = hub.inner.lock().await;
        let prev = guard
            .ws_tx
            .as_ref()
            .map(|c| !c.is_closed())
            .unwrap_or(false)
            || guard
                .http_last_seen_ms
                .map(|t| Utc::now().timestamp_millis() - t < 26_000)
                .unwrap_or(false);
        guard.ws_conn_id = conn_id;
        guard.ws_tx = Some(tx);
        guard.last_seen_ms = Some(Utc::now().timestamp_millis());
        guard.http_last_seen_ms = None;
        (prev, guard.queue.drain(..).collect())
    };
    if !was_connected {
        logger::ok("Photoshop 桥接已连接", Some("通道=WebSocket 实时双工"));
    }
    hub.status_notify.notify_one();

    for cmd in queued {
        if let Ok(text) = serde_json::to_string(&cmd) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    }

    loop {
        tokio::select! {
            maybe_out = rx.recv() => {
                match maybe_out {
                    Some(text) => {
                        if socket.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            maybe_in = socket.recv() => {
                match maybe_in {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(msg) = serde_json::from_str::<WsIncoming>(&text) {
                            match msg.msg_type.as_str() {
                                "doc" => {
                                    let changed = {
                                        let mut guard = hub.inner.lock().await;
                                        guard.last_seen_ms = Some(Utc::now().timestamp_millis());
                                        if let Some(doc) = msg.doc {
                                            if guard.doc != doc {
                                                guard.doc = doc;
                                                true
                                            } else {
                                                false
                                            }
                                        } else {
                                            false
                                        }
                                    };
                                    if changed {
                                        hub.status_notify.notify_one();
                                    }
                                }
                                "reply" => {
                                    if let Some(id) = msg.id {
                                        let sender = {
                                            let mut guard = hub.inner.lock().await;
                                            guard.last_seen_ms = Some(Utc::now().timestamp_millis());
                                            guard.pending.remove(&id)
                                        };
                                        if let Some(s) = sender {
                                            let result = if msg.ok.unwrap_or(false) {
                                                Ok(msg.data.unwrap_or(serde_json::Value::Null))
                                            } else {
                                                Err(anyhow!(msg
                                                    .error
                                                    .unwrap_or_else(|| "Photoshop 操作失败".to_string())))
                                            };
                                            let _ = s.send(result);
                                        }
                                    }
                                }
                                "ping" => {
                                    {
                                        let mut guard = hub.inner.lock().await;
                                        guard.last_seen_ms = Some(Utc::now().timestamp_millis());
                                    }
                                    let _ = socket
                                        .send(Message::Text(r#"{"type":"pong"}"#.into()))
                                        .await;
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(Message::Ping(bytes))) => {
                        {
                            let mut guard = hub.inner.lock().await;
                            guard.last_seen_ms = Some(Utc::now().timestamp_millis());
                        }
                        if socket.send(Message::Pong(bytes)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }

    let closed_active = {
        let mut guard = hub.inner.lock().await;
        if guard.ws_conn_id == conn_id {
            guard.ws_tx = None;
            guard.http_last_seen_ms = None;
            guard.doc = PsDocSnapshot::default();
            true
        } else {
            false
        }
    };
    if closed_active {
        logger::info("Photoshop 桥接已断开", Some("WebSocket 连接关闭"));
    }
    hub.status_notify.notify_one();
}

/// 实时文档/选区推送端点（用于 HTTP 兜底模式下的 UXP 事件驱动推送）
async fn doc_event_handler(
    State(hub): State<PsBridgeHub>,
    Json(body): Json<PollBody>,
) -> impl IntoResponse {
    let changed = {
        let mut guard = hub.inner.lock().await;
        let now = Utc::now().timestamp_millis();
        guard.last_seen_ms = Some(now);
        let ws_alive = guard
            .ws_tx
            .as_ref()
            .map(|c| !c.is_closed())
            .unwrap_or(false);
        if !ws_alive {
            guard.http_last_seen_ms = Some(now);
        }
        if let Some(doc) = body.doc {
            if guard.doc != doc {
                guard.doc = doc;
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    if changed {
        hub.status_notify.notify_one();
    }
    Json(serde_json::json!({ "ok": true }))
}

async fn poll_handler(
    State(hub): State<PsBridgeHub>,
    Json(body): Json<PollBody>,
) -> impl IntoResponse {
    let mut status_changed = false;
    let mut instant_handshake = body.initial;
    {
        let mut guard = hub.inner.lock().await;
        let now = Utc::now().timestamp_millis();
        let ws_alive = guard
            .ws_tx
            .as_ref()
            .map(|c| !c.is_closed())
            .unwrap_or(false);
        let was_disconnected = !ws_alive
            && guard
                .http_last_seen_ms
                .map(|t| now - t >= 26_000)
                .unwrap_or(true);
        guard.last_seen_ms = Some(now);
        guard.http_last_seen_ms = Some(now);
        if let Some(doc) = body.doc {
            if guard.doc != doc {
                guard.doc = doc;
                status_changed = true;
            }
        }
        if was_disconnected {
            status_changed = true;
            instant_handshake = true;
            logger::ok("Photoshop 桥接已连接", Some("通道=HTTP 长轮询兜底"));
        }
        if let Some(cmd) = guard.queue.pop_front() {
            if status_changed {
                drop(guard);
                hub.status_notify.notify_one();
            }
            return Json(serde_json::to_value(cmd).unwrap_or_default());
        }
    }
    if status_changed {
        hub.status_notify.notify_one();
    }
    // 首次建连或重连握手立即返回，避免 HTTP 兜底模式卡 18s 才显示“已连接”
    if instant_handshake {
        return Json(serde_json::json!({ "idle": true, "connected": true }));
    }

    let _ = tokio::time::timeout(Duration::from_secs(18), hub.notify.notified()).await;

    let mut guard = hub.inner.lock().await;
    let now = Utc::now().timestamp_millis();
    guard.last_seen_ms = Some(now);
    guard.http_last_seen_ms = Some(now);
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

    // 高速 PNG 编码（CompressionType::Fast + FilterType::Sub，比默认压缩快 8~15 倍）并放到阻塞线程池
    let saved: Result<String> = match tokio::task::spawn_blocking(move || -> Result<String> {
        let png_bytes = AppStorage::encode_pixels_fast_png(w, h, ch, &body)?;
        let capture_id = format!("cap_{}", Uuid::new_v4().simple());
        storage.save_png(&capture_id, &png_bytes)?;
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

    let preview_url = AppStorage::image_protocol_url(&capture_id, None);
    let selection_bounds = match (q.sel_left, q.sel_top, q.sel_right, q.sel_bottom) {
        (Some(left), Some(top), Some(right), Some(bottom)) if right > left && bottom > top => {
            Some(SelectionBounds {
                left,
                top,
                right,
                bottom,
                width: right - left,
                height: bottom - top,
            })
        }
        _ => None,
    };
    let context_padding_pct = q.context_padding_pct.unwrap_or(0).min(60);
    let mask_image_id = q
        .mask_image_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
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
        preview_data_url: preview_url,
        selection_bounds,
        context_padding_pct,
        mask_image_id,
    };

    (StatusCode::OK, Json(captured)).into_response()
}

fn extract_gray8_mask(w: u32, h: u32, channels: u8, body: &[u8]) -> Result<Vec<u8>, String> {
    let pixels = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| "蒙版尺寸过大".to_string())?;
    if channels == 1 {
        if body.len() < pixels {
            return Err(format!(
                "蒙版数据长度不足: got {}, expected {}",
                body.len(),
                pixels
            ));
        }
        return Ok(body[..pixels].to_vec());
    }
    if channels != 4 {
        return Err(format!(
            "不支持的蒙版通道数: {}（仅支持 1=灰度 或 4=RGBA）",
            channels
        ));
    }
    let expected = pixels
        .checked_mul(4)
        .ok_or_else(|| "蒙版尺寸过大".to_string())?;
    if body.len() < expected {
        return Err(format!(
            "蒙版数据长度不足: got {}, expected {}",
            body.len(),
            expected
        ));
    }
    let rgba = &body[..expected];
    let mut r_min = 255u8;
    let mut r_max = 0u8;
    let mut a_min = 255u8;
    let mut a_max = 0u8;
    let (rgba_pixels, _) = rgba.as_chunks::<4>();
    for px in rgba_pixels {
        r_min = r_min.min(px[0]);
        r_max = r_max.max(px[0]);
        a_min = a_min.min(px[3]);
        a_max = a_max.max(px[3]);
    }
    let alpha_meaningful = a_min < 250 && a_max > 5;
    let red_meaningful = r_min < 250 && r_max > 5;
    let use_alpha = alpha_meaningful || (!red_meaningful && a_min != 255);
    Ok(rgba_pixels
        .iter()
        .map(|px| if use_alpha { px[3] } else { px[0] })
        .collect())
}

async fn upload_mask_handler(
    State(hub): State<PsBridgeHub>,
    Query(q): Query<UploadMaskQuery>,
    body: Bytes,
) -> impl IntoResponse {
    let limit_bytes = hub.max_upload_bytes();
    if body.len() > limit_bytes {
        let limit_mb = limit_bytes / (1024 * 1024);
        let body_mb = body.len() as f64 / (1024.0 * 1024.0);
        logger::warn(
            "蒙版上传被拒绝：超过上限",
            Some(&format!(
                "{}×{} · 原始像素 {:.1}MB · 上限 {}MB",
                q.width, q.height, body_mb, limit_mb
            )),
        );
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({
                "error": format!(
                    "蒙版像素数据过大（{:.1} MB），当前上限 {} MB",
                    body_mb, limit_mb
                )
            })),
        )
            .into_response();
    }
    if q.width == 0 || q.height == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "蒙版宽高必须大于 0" })),
        )
            .into_response();
    }
    if !matches!(q.channels, 1 | 4) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": format!("不支持的蒙版通道数: {}（仅支持 1 或 4）", q.channels) })),
        )
            .into_response();
    }
    let pixels = (q.width as u64)
        .checked_mul(q.height as u64)
        .and_then(|p| if q.channels == 4 { p.checked_mul(4) } else { Some(p) });
    let Some(expected) = pixels else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "蒙版尺寸过大" })),
        )
            .into_response();
    };
    if (body.len() as u64) < expected {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!("蒙版数据长度不足: got {}, expected {}", body.len(), expected)
            })),
        )
            .into_response();
    }

    let w = q.width;
    let h = q.height;
    let channels = q.channels;
    let storage = hub.storage.clone();
    let saved: Result<String, String> = match tokio::task::spawn_blocking(
        move || -> Result<String, String> {
            let gray = extract_gray8_mask(w, h, channels, &body)?;
            let png_bytes =
                AppStorage::encode_gray8_fast_png(w, h, &gray).map_err(|e| e.to_string())?;
            let mask_id = format!("mask_{}", Uuid::new_v4().simple());
            storage
                .save_png(&mask_id, &png_bytes)
                .map_err(|e| e.to_string())?;
            Ok(mask_id)
        },
    )
    .await
    {
        Ok(res) => res,
        Err(e) => Err(format!("蒙版编码任务异常: {}", e)),
    };
    match saved {
        Ok(mask_id) => (
            StatusCode::OK,
            Json(serde_json::json!({ "maskImageId": mask_id })),
        )
            .into_response(),
        Err(e) => {
            logger::error(
                "蒙版编码或保存失败",
                Some(&format!("{}×{} · ch={} · {}", w, h, q.channels, e)),
            );
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    }
}

async fn get_mask_raw_handler(
    State(hub): State<PsBridgeHub>,
    Path(id): Path<String>,
    Query(q): Query<MaskRawQuery>,
) -> impl IntoResponse {
    let w = q.w;
    let h = q.h;
    if w == 0
        || h == 0
        || w > 16384
        || h > 16384
        || (w as u64) * (h as u64) > 67_108_864
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "蒙版目标尺寸无效" })),
        )
            .into_response();
    }
    let storage = hub.storage.clone();
    match tokio::task::spawn_blocking(move || storage.read_mask_as_gray8_resized(&id, w, h)).await {
        Ok(Ok((orig_w, orig_h, bytes))) => {
            let mut response = Response::new(axum::body::Body::from(bytes));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                axum::http::HeaderValue::from_static("application/octet-stream"),
            );
            if let Ok(value) = axum::http::HeaderValue::from_str(&orig_w.to_string()) {
                response.headers_mut().insert(
                    axum::http::HeaderName::from_static("x-cb-mask-orig-width"),
                    value,
                );
            }
            if let Ok(value) = axum::http::HeaderValue::from_str(&orig_h.to_string()) {
                response.headers_mut().insert(
                    axum::http::HeaderName::from_static("x-cb-mask-orig-height"),
                    value,
                );
            }
            response
        }
        Ok(Err(e)) => {
            if e.to_string().contains("Image not found") {
                StatusCode::NOT_FOUND.into_response()
            } else {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn get_image_handler(
    State(hub): State<PsBridgeHub>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let storage = hub.storage.clone();
    match tokio::task::spawn_blocking(move || storage.read_png(&id)).await {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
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
        assert!(is_allowed_origin("uxp://dev.canvasbridge.ps"));
        assert!(is_allowed_origin("plugin://dev.canvasbridge.ps"));
        assert!(is_allowed_origin("file://"));
        assert!(!is_allowed_origin("https://evil.example.com"));
        assert!(!is_allowed_origin("http://127.0.0.1.evil.com"));
    }

    #[tokio::test]
    async fn test_ws_disconnect_clears_connected_immediately() {
        let storage = AppStorage::new().unwrap();
        let hub = PsBridgeHub::new(27182, storage, 16 * 1024 * 1024);
        let (tx, _rx) = mpsc::unbounded_channel::<String>();
        {
            let mut g = hub.inner.lock().await;
            g.ws_conn_id = 1;
            g.ws_tx = Some(tx);
            g.last_seen_ms = Some(Utc::now().timestamp_millis());
            g.http_last_seen_ms = None;
        }
        assert!(hub.status(true).await.connected);

        // 模拟 WebSocket 断开：即使 last_seen_ms 刚刚更新过，也不应再拖延 26 秒才显示断开
        {
            let mut g = hub.inner.lock().await;
            g.ws_tx = None;
            g.http_last_seen_ms = None;
        }
        assert!(!hub.status(false).await.connected);
    }

    #[tokio::test]
    async fn test_upload_mask_and_mask_raw_roundtrip() {
        let base = std::env::temp_dir().join(format!(
            "cb_bridge_mask_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let storage = AppStorage::from_root(base.clone());
        let hub = PsBridgeHub::new(0, storage, 16 * 1024 * 1024);
        let app = build_bridge_router(hub);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let http = reqwest::Client::new();
        let base_url = format!("http://{}", addr);

        // 1. Gray8 2x2 上传 + 原尺寸读取往返
        let upload = http
            .post(format!(
                "{}/bridge/upload-mask?width=2&height=2&channels=1",
                base_url
            ))
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(vec![0u8, 255, 128, 64])
            .send()
            .await
            .unwrap();
        assert_eq!(upload.status(), StatusCode::OK);
        let body: serde_json::Value = upload.json().await.unwrap();
        let mask_id = body
            .get("maskImageId")
            .and_then(|v| v.as_str())
            .expect("maskImageId")
            .to_string();
        assert!(mask_id.starts_with("mask_"));

        let raw = http
            .get(format!(
                "{}/bridge/mask-raw/{}?w=2&h=2",
                base_url, mask_id
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(raw.status(), StatusCode::OK);
        assert_eq!(
            raw.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/octet-stream")
        );
        assert_eq!(
            raw.headers()
                .get("x-cb-mask-orig-width")
                .and_then(|v| v.to_str().ok()),
            Some("2")
        );
        assert_eq!(
            raw.headers()
                .get("x-cb-mask-orig-height")
                .and_then(|v| v.to_str().ok()),
            Some("2")
        );
        assert_eq!(raw.bytes().await.unwrap().as_ref(), &[0u8, 255, 128, 64]);

        // 2. 重采样到 4x4 返回 16 字节灰度，并携带原始尺寸响应头
        let resized = http
            .get(format!(
                "{}/bridge/mask-raw/{}?w=4&h=4",
                base_url, mask_id
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(resized.status(), StatusCode::OK);
        assert_eq!(
            resized
                .headers()
                .get("x-cb-mask-orig-width")
                .and_then(|v| v.to_str().ok()),
            Some("2")
        );
        assert_eq!(
            resized
                .headers()
                .get("x-cb-mask-orig-height")
                .and_then(|v| v.to_str().ok()),
            Some("2")
        );
        assert_eq!(resized.bytes().await.unwrap().len(), 16);

        // 3. RGBA 上传：alpha 全不透明时提取 R 通道
        let rgba = vec![10u8, 0, 0, 255, 250, 0, 0, 255, 100, 0, 0, 255, 0, 0, 0, 255];
        let upload_rgba = http
            .post(format!(
                "{}/bridge/upload-mask?width=2&height=2&channels=4",
                base_url
            ))
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(rgba)
            .send()
            .await
            .unwrap();
        assert_eq!(upload_rgba.status(), StatusCode::OK);
        let rgba_body: serde_json::Value = upload_rgba.json().await.unwrap();
        let mask_id_rgba = rgba_body
            .get("maskImageId")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string();
        let raw_rgba = http
            .get(format!(
                "{}/bridge/mask-raw/{}?w=2&h=2",
                base_url, mask_id_rgba
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(raw_rgba.status(), StatusCode::OK);
        assert_eq!(
            raw_rgba.bytes().await.unwrap().as_ref(),
            &[10u8, 250, 100, 0]
        );

        // 4. 非法尺寸与通道拒绝
        let bad_zero = http
            .get(format!(
                "{}/bridge/mask-raw/{}?w=0&h=2",
                base_url, mask_id
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_zero.status(), StatusCode::BAD_REQUEST);
        let bad_large = http
            .get(format!(
                "{}/bridge/mask-raw/{}?w=8193&h=8192",
                base_url, mask_id
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_large.status(), StatusCode::BAD_REQUEST);
        let bad_upload = http
            .post(format!(
                "{}/bridge/upload-mask?width=0&height=2&channels=1",
                base_url
            ))
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(vec![0u8; 2])
            .send()
            .await
            .unwrap();
        assert_eq!(bad_upload.status(), StatusCode::BAD_REQUEST);
        let bad_channels = http
            .post(format!(
                "{}/bridge/upload-mask?width=2&height=2&channels=3",
                base_url
            ))
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(vec![0u8; 12])
            .send()
            .await
            .unwrap();
        assert_eq!(bad_channels.status(), StatusCode::BAD_REQUEST);

        // 5. 缺失蒙版返回 404
        let missing = http
            .get(format!("{}/bridge/mask-raw/mask_missing?w=2&h=2", base_url))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        server.abort();
        let _ = std::fs::remove_dir_all(&base);
    }
}
