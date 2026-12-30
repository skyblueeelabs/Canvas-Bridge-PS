use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use chrono::Utc;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::ImageEncoder;
use reqwest::multipart::{Form, Part};
use reqwest::Client;
use serde_json::{json, Value};
use tokio::task::JoinSet;

use crate::models::{
    FetchModelsResult, GenerateRequest, ProviderBalance, ProviderProfile, ProviderProtocol,
    SdLoraItem, SdLoraSelection, SdWebUiResources, RUNNINGHUB_DEFAULT_MODELS,
};

const TIMEOUT_MODELS: Duration = Duration::from_secs(35);
const TIMEOUT_POLISH: Duration = Duration::from_secs(45);
const TIMEOUT_IMAGE_GEN: Duration = Duration::from_secs(240);
const RUNNINGHUB_MAX_POLL_ATTEMPTS: usize = 110;

/// 自适应轮询间隔：前期更灵敏，中后期渐进退避降低无效尾部等待
fn runninghub_poll_delay(attempt: usize) -> Duration {
    match attempt {
        0..=2 => Duration::from_millis(800),
        3..=6 => Duration::from_millis(1200),
        7..=14 => Duration::from_millis(1800),
        _ => Duration::from_millis(2500),
    }
}

pub struct DecodedImage {
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

fn normalize_base(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn openai_v1_url(base_url: &str, suffix: &str) -> String {
    let base = normalize_base(base_url);
    let clean_suffix = suffix.trim_start_matches('/');
    // 兼容已经带版本段的基址：/v1、火山方舟 /v3、智谱 /v4 等
    let last_seg = base.rsplit('/').next().unwrap_or("");
    let versioned = last_seg.len() >= 2
        && last_seg.starts_with('v')
        && last_seg[1..].chars().all(|c| c.is_ascii_digit());
    if base.ends_with("/v1") || versioned {
        format!("{}/{}", base, clean_suffix)
    } else {
        format!("{}/v1/{}", base, clean_suffix)
    }
}

fn is_likely_image_model(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    // sora_image / sora-image 属于生图模型，优先于下方 "sora" 视频排除规则放行
    if lower.contains("sora_image") || lower.contains("sora-image") {
        return true;
    }
    let excluded = [
        "embedding",
        "whisper",
        "tts",
        "audio",
        "moderation",
        "transcribe",
        "realtime",
        "video",
        "sora",
        "veo",
        "kling",
        "rerank",
        "i2v",
        "t2v",
        "r2v",
        "v2v",
        "happywan",
    ];
    if excluded.iter().any(|k| lower.contains(k)) {
        return false;
    }
    let included = [
        "image",
        "t2i",
        "i2i",
        "flux",
        "dall-e",
        "dalle",
        "imagen",
        "seedream",
        "seededit",
        "sdxl",
        "sd3",
        "stable-diffusion",
        "wan",
        "kolors",
        "ideogram",
        "midjourney",
        "mj",
        "recraft",
        "hidream",
        "kontext",
        "bagel",
        "banana",
        "cogview",
        "hunyuan-image",
        "rhart",
        "jimeng",
        "muse-image",
        "grok-2-image",
        "gpt-4o-image",
        "sora_image",
    ];
    included.iter().any(|k| lower.contains(k))
}

fn push_unique_model(list: &mut Vec<String>, model: String) {
    let trimmed = model.trim();
    if !trimmed.is_empty() && !list.iter().any(|x| x == trimmed) {
        list.push(trimmed.to_string());
    }
}

fn extract_model_id_from_item(item: &Value, strip_models_prefix: bool) -> Option<String> {
    let raw = item
        .as_str()
        .or_else(|| item.get("id").and_then(|v| v.as_str()))
        .or_else(|| item.get("model_name").and_then(|v| v.as_str()))
        .or_else(|| item.get("name").and_then(|v| v.as_str()))?;
    let trimmed = raw.trim();
    let cleaned = if strip_models_prefix {
        trimmed.strip_prefix("models/").unwrap_or(trimmed)
    } else {
        trimmed
    };
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

fn extract_model_ids_from_json(json: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut collect_arr = |arr: &[Value], strip_models_prefix: bool| {
        for item in arr {
            if let Some(id) = extract_model_id_from_item(item, strip_models_prefix) {
                push_unique_model(&mut out, id);
            }
        }
    };

    if let Some(arr) = json.get("data").and_then(|v| v.as_array()) {
        collect_arr(arr, false);
    } else if let Some(arr) = json
        .get("data")
        .and_then(|v| v.get("data"))
        .and_then(|v| v.as_array())
    {
        collect_arr(arr, false);
    }
    if let Some(arr) = json.get("models").and_then(|v| v.as_array()) {
        collect_arr(arr, true);
    }
    if let Some(arr) = json.as_array() {
        collect_arr(arr, false);
    }
    out
}

enum ModelsHttpOutcome {
    Ok {
        models: Vec<String>,
        compliance_filtered_cn: bool,
    },
    HttpError {
        status: u16,
        body: String,
    },
    OtherError(String),
}

fn is_runninghub_profile(profile: &ProviderProfile) -> bool {
    if profile.protocol == ProviderProtocol::RunningHub {
        return true;
    }
    if profile.preset_tag.eq_ignore_ascii_case("runninghub") {
        return true;
    }
    let lower = profile.base_url.trim().to_ascii_lowercase();
    lower.contains("runninghub.cn") || lower.contains("runninghub.ai")
}

async fn send_models_once(client: &Client, url: &str, api_key: &str) -> Result<reqwest::Response, reqwest::Error> {
    let mut builder = client.get(url).timeout(TIMEOUT_MODELS);
    if !api_key.is_empty() {
        builder = builder.bearer_auth(api_key);
    }
    builder.send().await
}

async fn request_models_endpoint(client: &Client, url: &str, api_key: &str) -> ModelsHttpOutcome {
    let resp = match send_models_once(client, url, api_key).await {
        Ok(r) => r,
        Err(first_err) => {
            // 若当前代理失效/端口未启动，复用常驻直连 Client 兜底（零冷建 TLS 开销）
            let direct = crate::net_proxy::shared_direct_client();
            match send_models_once(direct, url, api_key).await {
                Ok(r) => r,
                Err(_) => {
                    return ModelsHttpOutcome::OtherError(format!(
                        "请求模型列表失败: {}",
                        describe_reqwest_error(&first_err, Some(url))
                    ));
                }
            }
        }
    };
    let status = resp.status();
    let compliance_filtered_cn = resp
        .headers()
        .get("x-compliance-filtered")
        .or_else(|| resp.headers().get("x-pricing-filtered"))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.eq_ignore_ascii_case("cn"))
        .unwrap_or(false);
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return ModelsHttpOutcome::HttpError {
            status: status.as_u16(),
            body: text,
        };
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(json) => ModelsHttpOutcome::Ok {
            models: extract_model_ids_from_json(&json),
            compliance_filtered_cn,
        },
        Err(_) => ModelsHttpOutcome::OtherError(format!(
            "模型列表响应不是合法 JSON: {}",
            truncate(&text, 180)
        )),
    }
}

pub async fn fetch_models(client: &Client, profile: &ProviderProfile) -> Result<FetchModelsResult> {
    let effective_protocol = if is_runninghub_profile(profile) {
        ProviderProtocol::RunningHub
    } else {
        profile.protocol.clone()
    };

    if effective_protocol != ProviderProtocol::RunningHub && profile.base_url.trim().is_empty() {
        return Err(anyhow!("请先填写 API Base URL"));
    }
    if !matches!(
        effective_protocol,
        ProviderProtocol::RunningHub | ProviderProtocol::SdWebUi
    ) && profile.api_key.trim().is_empty()
    {
        return Err(anyhow!("请先填写 API Key"));
    }

    let mut all_models: Vec<String> = Vec::new();
    let mut tokeness_cn_filtered = false;

    match effective_protocol {
        ProviderProtocol::OpenAiCompat => {
            let api_key = profile.api_key.trim();
            let primary_url = openai_v1_url(&profile.base_url, "models");
            let parsed_base = url::Url::parse(profile.base_url.trim()).ok();
            let origin = parsed_base
                .as_ref()
                .map(|u| u.origin().ascii_serialization())
                .filter(|o| o != "null");
            let host_lower = parsed_base
                .as_ref()
                .and_then(|u| u.host_str())
                .map(|h| h.to_ascii_lowercase())
                .unwrap_or_default();
            let is_tokeness_ai = host_lower == "tokeness.ai" || host_lower.ends_with(".tokeness.ai");
            let is_tokeness_any = is_tokeness_ai || host_lower.contains("tokeness.dev");

            let mut primary_err: Option<anyhow::Error> = None;
            let mut should_try_fallback = false;

            match request_models_endpoint(client, &primary_url, api_key).await {
                ModelsHttpOutcome::Ok {
                    models,
                    compliance_filtered_cn,
                } => {
                    if is_tokeness_any && compliance_filtered_cn {
                        tokeness_cn_filtered = true;
                    }
                    for m in models {
                        push_unique_model(&mut all_models, m);
                    }
                    if all_models.is_empty() {
                        should_try_fallback = true;
                    }
                }
                ModelsHttpOutcome::HttpError { status, body } => {
                    primary_err = Some(anyhow!(
                        "拉取模型失败 (HTTP {}): {}",
                        status,
                        truncate(&body, 240)
                    ));
                    if matches!(status, 404 | 405) || is_tokeness_any {
                        should_try_fallback = true;
                    }
                }
                ModelsHttpOutcome::OtherError(msg) => {
                    primary_err = Some(anyhow!("{}", msg));
                    if is_tokeness_any {
                        should_try_fallback = true;
                    }
                }
            }

            if should_try_fallback {
                let mut fallback_urls: Vec<String> = Vec::new();
                let mut add_fallback = |u: String| {
                    if u != primary_url && !fallback_urls.iter().any(|x| x == &u) {
                        fallback_urls.push(u);
                    }
                };
                if is_tokeness_ai {
                    add_fallback("https://n.tokeness.dev/v1/models".to_string());
                    add_fallback("https://tokeness.ai/api/pricing".to_string());
                } else {
                    if let Some(ref orig) = origin {
                        add_fallback(format!("{}/api/pricing", orig));
                    }
                    if host_lower.contains("tokeness.dev") {
                        add_fallback("https://tokeness.ai/api/pricing".to_string());
                    }
                }

                for fb_url in fallback_urls {
                    if let ModelsHttpOutcome::Ok {
                        models,
                        compliance_filtered_cn,
                    } = request_models_endpoint(client, &fb_url, api_key).await
                    {
                        if is_tokeness_any && compliance_filtered_cn {
                            tokeness_cn_filtered = true;
                        }
                        for m in models {
                            push_unique_model(&mut all_models, m);
                        }
                        if !all_models.is_empty() {
                            break;
                        }
                    }
                }
            }

            if all_models.is_empty() {
                if let Some(err) = primary_err {
                    return Err(err);
                }
            }
        }
        ProviderProtocol::Gemini => {
            let base = normalize_base(&profile.base_url);
            let url = if base.ends_with("/v1beta") {
                format!("{}/models?pageSize=100", base)
            } else {
                format!("{}/v1beta/models?pageSize=100", base)
            };
            let resp = client
                .get(&url)
                .timeout(TIMEOUT_MODELS)
                .header("x-goog-api-key", profile.api_key.trim())
                .bearer_auth(profile.api_key.trim())
                .send()
                .await
                .map_err(|e| anyhow!("请求 Gemini 模型列表失败: {}", describe_reqwest_error(&e, Some(&url))))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(anyhow!(
                    "拉取 Gemini 模型失败 (HTTP {}): {}",
                    status.as_u16(),
                    truncate(&text, 240)
                ));
            }
            let json: Value = serde_json::from_str(&text)?;
            for m in extract_model_ids_from_json(&json) {
                push_unique_model(&mut all_models, m);
            }
        }
        ProviderProtocol::RunningHub => {
            for &m in RUNNINGHUB_DEFAULT_MODELS {
                push_unique_model(&mut all_models, m.to_string());
            }
            for m in &profile.all_models {
                push_unique_model(&mut all_models, m.clone());
            }
        }
        ProviderProtocol::SdWebUi => {
            let sd_models = fetch_sd_webui_models(profile).await?;
            for m in sd_models {
                push_unique_model(&mut all_models, m);
            }
        }
    }

    // 始终合并用户手动添加的模型，刷新模型列表时永不丢失
    for m in &profile.custom_models {
        push_unique_model(&mut all_models, m.clone());
    }

    all_models.sort();
    let image_models: Vec<String> = if matches!(
        effective_protocol,
        ProviderProtocol::RunningHub | ProviderProtocol::SdWebUi
    ) {
        all_models.clone()
    } else {
        all_models
            .iter()
            .filter(|m| is_likely_image_model(m))
            .cloned()
            .collect()
    };
    let warning = if tokeness_cn_filtered && image_models.is_empty() {
        Some("检测到 Tokeness 对当前国内 IP 开启了合规过滤（隐藏了海外生图模型）。请确认系统代理已开启且 tokeness.ai 走海外节点，或直接手动添加模型 ID。".to_string())
    } else {
        None
    };
    let total = all_models.len();
    Ok(FetchModelsResult {
        image_models,
        all_models,
        total,
        warning,
    })
}

pub async fn generate_images(
    client: &Client,
    profile: &ProviderProfile,
    req: &GenerateRequest,
    input_images: Vec<(String, String, Vec<u8>)>, // (filename, mime, bytes)
) -> Result<Vec<DecodedImage>> {
    let input_images = input_images.as_slice();
    let effective_protocol = if is_runninghub_profile(profile) {
        ProviderProtocol::RunningHub
    } else {
        profile.protocol.clone()
    };
    if effective_protocol != ProviderProtocol::RunningHub && profile.base_url.trim().is_empty() {
        return Err(anyhow!("请先在供应商设置中填写 Base URL"));
    }
    if effective_protocol != ProviderProtocol::SdWebUi && profile.api_key.trim().is_empty() {
        return Err(anyhow!("请先在供应商设置中填写 API Key"));
    }
    if !profile.supports_image {
        return Err(anyhow!(
            "当前供应商未开启「支持图像」能力，请先在「供应商」中勾选"
        ));
    }
    let model = if !req.model.trim().is_empty() {
        req.model.trim().to_string()
    } else {
        profile.default_model.trim().to_string()
    };
    let is_runninghub_webapp =
        effective_protocol == ProviderProtocol::RunningHub && !profile.auth_code.trim().is_empty();
    let is_sd_webui = effective_protocol == ProviderProtocol::SdWebUi;
    if model.is_empty() && !is_runninghub_webapp && !is_sd_webui {
        return Err(anyhow!("请先选择一个生图模型"));
    }

    // 上游偶发繁忙（429 / 5xx 尤其 509 resource_busy）自动重试一次
    let mut last_err: Option<anyhow::Error> = None;
    for attempt in 0..2u32 {
        let result = match effective_protocol {
            ProviderProtocol::OpenAiCompat => {
                generate_openai_compat(client, profile, &model, req, input_images).await
            }
            ProviderProtocol::Gemini => {
                generate_gemini(client, profile, &model, req, input_images).await
            }
            ProviderProtocol::RunningHub => {
                generate_runninghub(client, profile, &model, req, input_images).await
            }
            ProviderProtocol::SdWebUi => {
                generate_sd_webui(profile, &model, req, input_images).await
            }
        };
        match result {
            Ok(images) => return Ok(images),
            Err(e) => {
                let msg = e.to_string();
                let transient = ["HTTP 429", "HTTP 500", "HTTP 502", "HTTP 503", "HTTP 504", "HTTP 509"]
                    .iter()
                    .any(|k| msg.contains(k));
                if attempt == 0 && transient {
                    crate::logger::warn(
                        "生图请求暂时失败，1.5s 后自动重试一次",
                        Some(&format!(
                            "provider={} · model={} · {}",
                            profile.name, model, e
                        )),
                    );
                    last_err = Some(e);
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    continue;
                }
                return Err(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("生成失败")))
}

fn compute_size_for_aspect(aspect: &str, tier: &str) -> Option<String> {
    let base: u32 = match tier {
        "2K" => 2048,
        "4K" => 4096,
        _ => 1024,
    };
    let pair = match aspect {
        "1:1" => Some((base, base)),
        "16:9" => Some(((base as f64 * 1.333).round() as u32, (base as f64 * 0.75).round() as u32)),
        "9:16" => Some(((base as f64 * 0.75).round() as u32, (base as f64 * 1.333).round() as u32)),
        "4:3" => Some(((base as f64 * 1.155).round() as u32, (base as f64 * 0.866).round() as u32)),
        "3:4" => Some(((base as f64 * 0.866).round() as u32, (base as f64 * 1.155).round() as u32)),
        "3:2" => Some(((base as f64 * 1.225).round() as u32, (base as f64 * 0.816).round() as u32)),
        "2:3" => Some(((base as f64 * 0.816).round() as u32, (base as f64 * 1.225).round() as u32)),
        _ => None,
    }?;
    // Align to multiples of 64 for broad model compatibility
    let w = ((pair.0 + 32) / 64).max(4) * 64;
    let h = ((pair.1 + 32) / 64).max(4) * 64;
    Some(format!("{}x{}", w, h))
}

/// 上游返回的错误，保留 HTTP 状态码，便于判断是否值得换一种编码方式重试
struct ApiFailure {
    status: Option<u16>,
    detail: String,
}

impl ApiFailure {
    fn new(status: Option<u16>, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
        }
    }

    /// 端点不存在 / 不支持该提交格式（如部分中转不接受 multipart 图生图）
    fn is_encoding_mismatch(&self) -> bool {
        matches!(
            self.status,
            Some(400) | Some(404) | Some(405) | Some(415) | Some(422) | Some(501)
        )
    }
}

fn to_data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{};base64,{}",
        mime,
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn strip_url_query(raw_url: &str) -> String {
    match raw_url.split_once('?') {
        Some((head, _)) => head.to_string(),
        None => raw_url.to_string(),
    }
}

fn describe_reqwest_error(err: &reqwest::Error, raw_url: Option<&str>) -> String {
    let mut hints: Vec<String> = Vec::new();
    if err.is_timeout() {
        hints.push("连接/读取超时".to_string());
    } else if err.is_connect() {
        hints.push("无法建立网络连接（请检查网络或代理设置）".to_string());
    }
    // 展开底层原因（DNS / 代理拒绝 / TLS 证书 / 连接重置等）
    let mut cur: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(err);
    let mut deepest = String::new();
    while let Some(src) = cur {
        let s = src.to_string();
        if !s.is_empty() {
            deepest = s;
        }
        cur = src.source();
    }
    if !deepest.is_empty() {
        let lower = deepest.to_ascii_lowercase();
        if lower.contains("certificate") || lower.contains("tls") || lower.contains("ssl") {
            hints.push(format!("TLS/证书校验失败: {}", truncate(&deepest, 160)));
        } else if lower.contains("dns") || lower.contains("lookup") || lower.contains("resolve") {
            hints.push(format!("域名解析失败: {}", truncate(&deepest, 160)));
        } else if lower.contains("proxy") {
            hints.push(format!("代理连接失败: {}", truncate(&deepest, 160)));
        } else {
            hints.push(truncate(&deepest, 180));
        }
    }
    let host_hint = raw_url
        .map(strip_url_query)
        .and_then(|u| url::Url::parse(&u).ok())
        .and_then(|u| u.host_str().map(|h| h.to_string()));
    let summary = if hints.is_empty() {
        truncate(&err.to_string(), 200)
    } else {
        hints.join("；")
    };
    match host_hint {
        Some(host) => format!("{} ({})", summary, host),
        None => summary,
    }
}

/// 下载上游返回的结果图 URL：支持原地重试与代理异常时自动直连兜底，避免白白浪费已生成的图片
async fn download_image_bytes(client: &Client, img_url: &str) -> Result<Vec<u8>> {
    let safe_url = strip_url_query(img_url);
    let mut last_err = String::new();

    for attempt in 0..3u32 {
        let use_direct = attempt == 2;
        let req_fut = if use_direct {
            crate::net_proxy::shared_direct_client()
                .get(img_url)
                .timeout(TIMEOUT_IMAGE_GEN)
                .send()
                .await
        } else {
            client.get(img_url).timeout(TIMEOUT_IMAGE_GEN).send().await
        };

        match req_fut {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    last_err = format!(
                        "下载结果图失败 (HTTP {}): {}",
                        status.as_u16(),
                        truncate(&body, 160)
                    );
                    // 4xx（如签名过期 403 / 404）不盲目重试
                    if status.as_u16() >= 400 && status.as_u16() < 500 && status.as_u16() != 408 && status.as_u16() != 429 {
                        break;
                    }
                } else {
                    match resp.bytes().await {
                        Ok(bytes) if !bytes.is_empty() => return Ok(bytes.to_vec()),
                        Ok(_) => last_err = "下载结果图为空".to_string(),
                        Err(e) => {
                            last_err = format!(
                                "读取结果图数据流失败: {}",
                                describe_reqwest_error(&e, Some(img_url))
                            );
                        }
                    }
                }
            }
            Err(e) => {
                last_err = format!(
                    "下载结果图失败: {}",
                    describe_reqwest_error(&e, Some(img_url))
                );
            }
        }

        if attempt < 2 {
            let next_mode = if attempt == 1 { "直连兜底" } else { "常规重试" };
            crate::logger::warn(
                "下载生成结果图失败，准备自动重试",
                Some(&format!(
                    "第 {}/3 次 ({}) · url={} · {}",
                    attempt + 2,
                    next_mode,
                    safe_url,
                    last_err
                )),
            );
            tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
        }
    }

    Err(anyhow!("{}", last_err))
}

async fn parse_api_response(
    resp: Result<reqwest::Response, reqwest::Error>,
    label: &str,
) -> Result<Value, ApiFailure> {
    let resp = resp.map_err(|e| ApiFailure::new(None, format!("{}请求失败: {}", label, e)))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(ApiFailure::new(
            Some(status.as_u16()),
            format!(
                "{}失败 (HTTP {}): {}",
                label,
                status.as_u16(),
                extract_error_message(&text)
            ),
        ));
    }
    serde_json::from_str(&text).map_err(|_| {
        ApiFailure::new(
            Some(status.as_u16()),
            format!("{}返回非 JSON: {}", label, truncate(&text, 220)),
        )
    })
}

fn is_gemini_native_image_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("gemini") || lower.contains("nano-banana") || lower.contains("banana")
}

fn is_strict_openai_gpt_image_1(model: &str, base_url: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let is_official_openai = base_url.to_ascii_lowercase().contains("api.openai.com");
    if is_official_openai && (lower.starts_with("gpt-image") || lower.starts_with("gpt-4o-image")) {
        return true;
    }
    lower == "gpt-image-1"
        || lower == "gpt-image-1-mini"
        || lower == "gpt-image-1.5"
        || lower.starts_with("gpt-image-1-")
        || lower.starts_with("gpt-4o-image")
}

fn is_gpt_image_family(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("gpt-image") || lower.starts_with("gpt-4o-image")
}

fn resolve_openai_size_and_quality(
    model: &str,
    base_url: &str,
    req: &GenerateRequest,
) -> (Option<String>, Option<&'static str>) {
    let lower = model.trim().to_ascii_lowercase();
    let tier = req.resolution_tier.trim();
    let aspect = req.aspect_ratio.trim();

    if is_strict_openai_gpt_image_1(model, base_url) {
        // OpenAI 官方 gpt-image-1 / 1.5 仅接受 1024x1024 / 1536x1024 / 1024x1536 / auto，清晰度由 quality 控制
        let quality = match tier {
            "2K" | "4K" => Some("high"),
            "1K" => Some("medium"),
            _ => None,
        };
        let size = if !req.size.trim().is_empty() && req.size != "auto" {
            Some(req.size.trim().to_string())
        } else {
            match aspect {
                "1:1" => Some("1024x1024".to_string()),
                "16:9" | "4:3" | "3:2" => Some("1536x1024".to_string()),
                "9:16" | "3:4" | "2:3" => Some("1024x1536".to_string()),
                _ => req.capture_bounds.as_ref().and_then(|b| {
                    if b.width <= 0 || b.height <= 0 {
                        return None;
                    }
                    let ratio = b.width as f64 / b.height as f64;
                    if ratio >= 1.2 {
                        Some("1536x1024".to_string())
                    } else if ratio <= 1.0 / 1.2 {
                        Some("1024x1536".to_string())
                    } else {
                        None
                    }
                }),
            }
        };
        return (size, quality);
    }

    if lower.contains("dall-e-3") {
        let quality = if matches!(tier, "2K" | "4K") {
            Some("hd")
        } else {
            None
        };
        let size = match aspect {
            "16:9" | "4:3" | "3:2" => Some("1792x1024".to_string()),
            "9:16" | "3:4" | "2:3" => Some("1024x1792".to_string()),
            "1:1" => Some("1024x1024".to_string()),
            _ => None,
        };
        return (size, quality);
    }

    // 通用 OpenAI 兼容生图模型（含中转 gpt-image-2.x / Seedream / Wan / Qwen / Flux 等）
    let quality = if is_gpt_image_family(model) {
        match tier {
            "2K" | "4K" => Some("high"),
            "1K" => Some("medium"),
            _ => None,
        }
    } else {
        None
    };

    let explicit_size = if !req.size.trim().is_empty() && req.size != "auto" {
        Some(req.size.trim().to_string())
    } else if !aspect.is_empty() && aspect != "auto" {
        compute_size_for_aspect(aspect, tier)
    } else if matches!(tier, "2K" | "4K") {
        // 比例为 auto 且用户主动选择了 2K / 4K：优先按选区实际比例（64px 对齐）算对应 2K/4K 尺寸，避免被压成 1K
        if let Some(b) = req.capture_bounds.as_ref().filter(|b| b.width > 0 && b.height > 0) {
            let max_edge: f64 = if tier == "4K" { 4096.0 } else { 2048.0 };
            let (bw, bh) = (b.width as f64, b.height as f64);
            let scale = max_edge / bw.max(bh);
            let align64 = |v: f64| (((v / 64.0).round() as u32).max(8)) * 64;
            Some(format!("{}x{}", align64(bw * scale), align64(bh * scale)))
        } else {
            compute_size_for_aspect("1:1", tier)
        }
    } else {
        None
    };

    (explicit_size, quality)
}

fn is_size_or_quality_rejected(err: &ApiFailure) -> bool {
    if !matches!(err.status, Some(400) | Some(422)) {
        return false;
    }
    let lower = err.detail.to_ascii_lowercase();
    lower.contains("size")
        || lower.contains("quality")
        || lower.contains("resolution")
        || lower.contains("dimension")
        || lower.contains("invalid_value")
}

async fn generate_openai_compat(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: &[(String, String, Vec<u8>)],
) -> Result<Vec<DecodedImage>> {
    // NewAPI / OneAPI 中转（如 Tokeness）的 Gemini / Banana 通道不支持 /v1/images/edits，
    // 但原生透传 /v1beta/models/{model}:generateContent（且支持 2K/4K 与选区宽高比）。
    // 优先尝试 Gemini 原生透传；若中转未挂载 /v1beta（404/405），无缝回退 OpenAI /v1/images/*。
    if is_gemini_native_image_model(model) {
        match generate_gemini(client, profile, model, req, input_images).await {
            Ok(imgs) => return Ok(imgs),
            Err(e) => {
                let msg = e.to_string();
                let route_missing = msg.contains("HTTP 404") || msg.contains("HTTP 405");
                if !route_missing {
                    return Err(e);
                }
                crate::logger::info(
                    "中转未启用 Gemini /v1beta 透传，回退 OpenAI 图像接口",
                    Some(&format!("model={} · {}", model, truncate(&msg, 120))),
                );
            }
        }
    }

    let count = req.count.clamp(1, 4);
    let (explicit_size, explicit_quality) =
        resolve_openai_size_and_quality(model, &profile.base_url, req);
    let size = explicit_size.as_deref();

    let response_json: Value = if input_images.is_empty() {
        // Text-to-Image via standard OpenAI JSON /v1/images/generations
        generate_openai_text2image(client, profile, model, req, count, size, explicit_quality)
            .await
            .map_err(|e| anyhow!(e.detail))?
    } else {
        // Image-to-Image via /v1/images/edits
        let url = openai_v1_url(&profile.base_url, "images/edits");
        let edit_ctx = OpenAiEditCtx {
            url: &url,
            profile,
            model,
            prompt: &req.prompt,
            input_images,
            count,
            size,
            quality: explicit_quality,
        };
        match edit_openai_multipart(client, &edit_ctx).await {
            Ok(v) => v,
            Err(first) if first.detail.to_ascii_lowercase().contains("gemini channel") => {
                // 即使模型别名不含 gemini/banana，只要上游提示属于 gemini channels，立即自动切换 Gemini 原生透传
                return generate_gemini(client, profile, model, req, input_images).await;
            }
            Err(first)
                if (size.is_some() || explicit_quality.is_some())
                    && is_size_or_quality_rejected(&first) =>
            {
                // 上游不支持当前大尺寸或 quality 字段时，自动去掉 size/quality 重试一次避免误报错
                let fallback_ctx = OpenAiEditCtx {
                    size: None,
                    quality: None,
                    ..edit_ctx
                };
                match edit_openai_multipart(client, &fallback_ctx).await {
                    Ok(v) => v,
                    Err(second) if second.is_encoding_mismatch() => {
                        edit_openai_json(client, &fallback_ctx)
                            .await
                            .map_err(|e| anyhow!(e.detail))?
                    }
                    Err(second) => return Err(anyhow!(second.detail)),
                }
            }
            Err(first) if first.is_encoding_mismatch() => {
                // 部分中转（如蚂蚁 MaaS）无法转换 multipart，改为 JSON + data URL 提交
                match edit_openai_json(client, &edit_ctx).await {
                    Ok(v) => v,
                    Err(second)
                        if (size.is_some() || explicit_quality.is_some())
                            && is_size_or_quality_rejected(&second) =>
                    {
                        let fallback_ctx = OpenAiEditCtx {
                            size: None,
                            quality: None,
                            ..edit_ctx
                        };
                        edit_openai_json(client, &fallback_ctx)
                            .await
                            .map_err(|e| anyhow!(e.detail))?
                    }
                    Err(second) => {
                        return Err(anyhow!(
                            "图生图失败\n· multipart 提交: {}\n· JSON 提交: {}",
                            first.detail,
                            second.detail
                        ))
                    }
                }
            }
            Err(first) => return Err(anyhow!(first.detail)),
        }
    };

    let mut out = Vec::new();
    if let Some(arr) = response_json.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(b64) = item.get("b64_json").and_then(|v| v.as_str()) {
                let raw = decode_base64_image(b64)?;
                out.push(normalize_to_png_async(raw).await?);
            } else if let Some(img_url) = item.get("url").and_then(|v| v.as_str()) {
                let dl = download_image_bytes(client, img_url).await?;
                out.push(normalize_to_png_async(dl).await?);
            }
        }
    }

    if out.is_empty() {
        return Err(anyhow!(
            "接口未返回图片数据: {}",
            truncate(&response_json.to_string(), 240)
        ));
    }
    Ok(out)
}

struct OpenAiEditCtx<'a> {
    url: &'a str,
    profile: &'a ProviderProfile,
    model: &'a str,
    prompt: &'a str,
    input_images: &'a [(String, String, Vec<u8>)],
    count: u8,
    size: Option<&'a str>,
    quality: Option<&'a str>,
}

async fn generate_openai_text2image(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    count: u8,
    size: Option<&str>,
    quality: Option<&str>,
) -> Result<Value, ApiFailure> {
    let url = openai_v1_url(&profile.base_url, "images/generations");
    let send_b64_param = !is_gpt_image_family(model);
    let build_payload =
        |with_response_format: bool, use_size: Option<&str>, use_quality: Option<&str>| {
            let mut payload = json!({
                "model": model,
                "prompt": req.prompt,
                "n": count,
            });
            if let Some(obj) = payload.as_object_mut() {
                if let Some(sz) = use_size {
                    // Only send size, never combine size + aspect_ratio
                    obj.insert("size".to_string(), Value::String(sz.to_string()));
                }
                if let Some(q) = use_quality {
                    obj.insert("quality".to_string(), Value::String(q.to_string()));
                }
                if with_response_format {
                    obj.insert(
                        "response_format".to_string(),
                        Value::String("b64_json".to_string()),
                    );
                }
            }
            payload
        };

    let resp = client
        .post(&url)
        .timeout(TIMEOUT_IMAGE_GEN)
        .bearer_auth(profile.api_key.trim())
        .json(&build_payload(send_b64_param, size, quality))
        .send()
        .await;
    match parse_api_response(resp, "文生图接口").await {
        Ok(v) => Ok(v),
        Err(first) if matches!(first.status, Some(400) | Some(422)) => {
            // 部分国产厂商/中转不支持 response_format=b64_json 或不支持高分辨率 size/quality，自动降级重试一次
            let drop_size_q = is_size_or_quality_rejected(&first);
            let next_b64 = if drop_size_q { send_b64_param } else { false };
            let next_size = if drop_size_q { None } else { size };
            let next_quality = if drop_size_q { None } else { quality };
            if next_b64 == send_b64_param && next_size == size && next_quality == quality {
                return Err(first);
            }
            let retry = client
                .post(&url)
                .timeout(TIMEOUT_IMAGE_GEN)
                .bearer_auth(profile.api_key.trim())
                .json(&build_payload(next_b64, next_size, next_quality))
                .send()
                .await;
            parse_api_response(retry, "文生图接口").await
        }
        Err(err) => Err(err),
    }
}

async fn edit_openai_multipart(
    client: &Client,
    ctx: &OpenAiEditCtx<'_>,
) -> Result<Value, ApiFailure> {
    let mut form = Form::new()
        .text("model", ctx.model.to_string())
        .text("prompt", ctx.prompt.to_string())
        .text("n", ctx.count.to_string());
    if let Some(sz) = ctx.size {
        form = form.text("size", sz.to_string());
    }
    if let Some(q) = ctx.quality {
        form = form.text("quality", q.to_string());
    }
    let field_name = if ctx.input_images.len() > 1 {
        "image[]"
    } else {
        "image"
    };
    for (fname, mime, bytes) in ctx.input_images {
        let base_part = Part::bytes(bytes.clone()).file_name(fname.clone());
        let part = match base_part.mime_str(mime) {
            Ok(p) => p,
            Err(_) => Part::bytes(bytes.clone()).file_name(fname.clone()),
        };
        form = form.part(field_name.to_string(), part);
    }

    let resp = client
        .post(ctx.url)
        .timeout(TIMEOUT_IMAGE_GEN)
        .bearer_auth(ctx.profile.api_key.trim())
        .multipart(form)
        .send()
        .await;
    parse_api_response(resp, "图生图接口(multipart)").await
}

async fn edit_openai_json(client: &Client, ctx: &OpenAiEditCtx<'_>) -> Result<Value, ApiFailure> {
    let images: Vec<String> = ctx
        .input_images
        .iter()
        .map(|(_, mime, bytes)| to_data_url(mime, bytes))
        .collect();
    let mut payload = json!({
        "model": ctx.model,
        "prompt": ctx.prompt,
        "n": ctx.count,
    });
    if let Some(obj) = payload.as_object_mut() {
        if let Some(sz) = ctx.size {
            obj.insert("size".to_string(), Value::String(sz.to_string()));
        }
        if let Some(q) = ctx.quality {
            obj.insert("quality".to_string(), Value::String(q.to_string()));
        }
        let image_value = if images.len() == 1 {
            Value::String(images[0].clone())
        } else {
            Value::Array(images.iter().cloned().map(Value::String).collect())
        };
        obj.insert("image".to_string(), image_value);
    }

    let resp = client
        .post(ctx.url)
        .timeout(TIMEOUT_IMAGE_GEN)
        .bearer_auth(ctx.profile.api_key.trim())
        .json(&payload)
        .send()
        .await;
    parse_api_response(resp, "图生图接口(JSON)").await
}

const GEMINI_ASPECT_RATIOS: &[(&str, f64)] = &[
    ("1:1", 1.0),
    ("4:3", 4.0 / 3.0),
    ("3:4", 3.0 / 4.0),
    ("3:2", 3.0 / 2.0),
    ("2:3", 2.0 / 3.0),
    ("16:9", 16.0 / 9.0),
    ("9:16", 9.0 / 16.0),
];

const IMAGEN_ASPECT_RATIOS: &[(&str, f64)] = &[
    ("1:1", 1.0),
    ("4:3", 4.0 / 3.0),
    ("3:4", 3.0 / 4.0),
    ("16:9", 16.0 / 9.0),
    ("9:16", 9.0 / 16.0),
];

/// 按对数宽高比距离选出最贴近选区/捕获尺寸的标准比例，避免模型默认输出 1:1 导致局部重绘构图偏移
fn closest_aspect_ratio(width: i32, height: i32, candidates: &[(&'static str, f64)]) -> &'static str {
    if width <= 0 || height <= 0 {
        return "1:1";
    }
    let ratio = width as f64 / height as f64;
    let mut best_label = "1:1";
    let mut best_dist = f64::INFINITY;
    for &(label, target) in candidates {
        let dist = (ratio / target).ln().abs();
        if dist < best_dist {
            best_dist = dist;
            best_label = label;
        }
    }
    best_label
}

async fn generate_gemini(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: &[(String, String, Vec<u8>)],
) -> Result<Vec<DecodedImage>> {
    let base = normalize_base(&profile.base_url);
    let prefix = if base.ends_with("/v1beta") {
        base
    } else if let Some(stripped) = base.strip_suffix("/v1") {
        format!("{}/v1beta", stripped.trim_end_matches('/'))
    } else {
        format!("{}/v1beta", base)
    };
    let clean_model = model.trim_start_matches("models/");
    let explicit_aspect = (!req.aspect_ratio.trim().is_empty() && req.aspect_ratio.trim() != "auto")
        .then(|| req.aspect_ratio.trim().to_string());

    // Imagen models use :predict; Gemini native image models use :generateContent
    if clean_model.to_ascii_lowercase().starts_with("imagen") {
        let url = format!("{}/models/{}:predict", prefix, clean_model);
        let mut params = json!({
            "sampleCount": req.count.clamp(1, 4)
        });
        let imagen_aspect = explicit_aspect.or_else(|| {
            req.capture_bounds
                .as_ref()
                .map(|b| closest_aspect_ratio(b.width, b.height, IMAGEN_ASPECT_RATIOS).to_string())
        });
        if let Some(ar) = imagen_aspect {
            params["aspectRatio"] = Value::String(ar);
        }
        let body = json!({
            "instances": [{ "prompt": req.prompt }],
            "parameters": params
        });
        let resp = client
            .post(&url)
            .timeout(TIMEOUT_IMAGE_GEN)
            .header("x-goog-api-key", profile.api_key.trim())
            .bearer_auth(profile.api_key.trim())
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "Imagen 生图失败 (HTTP {}): {}",
                status.as_u16(),
                extract_error_message(&text)
            ));
        }
        let v: Value = serde_json::from_str(&text)?;
        let mut out = Vec::new();
        if let Some(preds) = v.get("predictions").and_then(|x| x.as_array()) {
            for p in preds {
                if let Some(b64) = p.get("bytesBase64Encoded").and_then(|x| x.as_str()) {
                    let raw = decode_base64_image(b64)?;
                    out.push(normalize_to_png_async(raw).await?);
                }
            }
        }
        if out.is_empty() {
            return Err(anyhow!("Imagen 响应中未找到图像数据"));
        }
        return Ok(out);
    }

    let url = format!("{}/models/{}:generateContent", prefix, clean_model);
    let mut parts: Vec<Value> = vec![json!({ "text": req.prompt })];
    for (_, mime, bytes) in input_images {
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        parts.push(json!({
            "inlineData": {
                "mimeType": mime,
                "data": b64
            }
        }));
    }

    let mut gen_cfg = json!({
        "responseModalities": ["TEXT", "IMAGE"]
    });
    let mut img_cfg = serde_json::Map::new();
    let gemini_aspect = explicit_aspect.or_else(|| {
        req.capture_bounds
            .as_ref()
            .map(|b| closest_aspect_ratio(b.width, b.height, GEMINI_ASPECT_RATIOS).to_string())
    });
    if let Some(ar) = gemini_aspect {
        img_cfg.insert("aspectRatio".to_string(), Value::String(ar));
    }
    if matches!(req.resolution_tier.as_str(), "1K" | "2K" | "4K") {
        img_cfg.insert("imageSize".to_string(), Value::String(req.resolution_tier.clone()));
    }
    if !img_cfg.is_empty() {
        gen_cfg["imageConfig"] = Value::Object(img_cfg);
    }

    let body = json!({
        "contents": [{ "role": "user", "parts": parts }],
        "generationConfig": gen_cfg
    });

    let count = req.count.clamp(1, 4) as usize;
    let api_key = profile.api_key.trim().to_string();

    if count == 1 {
        return call_gemini_generate_once(client, &url, &api_key, &body).await;
    }

    // Gemini generateContent 单次通常只返回 1 张图，选 2/4 张时并发发起多路请求并支持整体取消
    let mut set = JoinSet::new();
    for _ in 0..count {
        let c = client.clone();
        let u = url.clone();
        let k = api_key.clone();
        let b = body.clone();
        set.spawn(async move { call_gemini_generate_once(&c, &u, &k, &b).await });
    }

    let mut out = Vec::new();
    let mut last_err: Option<anyhow::Error> = None;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(Ok(mut imgs)) => {
                if let Some(first) = imgs.drain(..).next() {
                    out.push(first);
                }
            }
            Ok(Err(e)) => last_err = Some(e),
            Err(e) => last_err = Some(anyhow!("Gemini 并发任务异常: {}", e)),
        }
    }

    if out.is_empty() {
        return Err(last_err.unwrap_or_else(|| anyhow!("Gemini 响应中未包含图片")));
    }
    Ok(out)
}

async fn call_gemini_generate_once(
    client: &Client,
    url: &str,
    api_key: &str,
    body: &Value,
) -> Result<Vec<DecodedImage>> {
    let resp = client
        .post(url)
        .timeout(TIMEOUT_IMAGE_GEN)
        .header("x-goog-api-key", api_key)
        .bearer_auth(api_key)
        .json(body)
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "Gemini 生图失败 (HTTP {}): {}",
            status.as_u16(),
            extract_error_message(&text)
        ));
    }

    let v: Value = serde_json::from_str(&text)?;
    let mut out = Vec::new();
    if let Some(cands) = v.get("candidates").and_then(|x| x.as_array()) {
        for cand in cands {
            if let Some(cparts) = cand
                .get("content")
                .and_then(|c| c.get("parts"))
                .and_then(|p| p.as_array())
            {
                for part in cparts {
                    let inline = part.get("inlineData").or_else(|| part.get("inline_data"));
                    if let Some(data) = inline.and_then(|i| i.get("data")).and_then(|d| d.as_str())
                    {
                        let raw = decode_base64_image(data)?;
                        out.push(normalize_to_png_async(raw).await?);
                    }
                }
            }
        }
    }

    if out.is_empty() {
        return Err(anyhow!(
            "Gemini 响应中未包含图片（可能只返回了文字或触发安全策略）: {}",
            truncate(&text, 240)
        ));
    }
    Ok(out)
}

fn normalize_runninghub_origin(base_url: &str) -> String {
    let mut s = base_url.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        return "https://www.runninghub.cn".to_string();
    }
    loop {
        if let Some(stripped) = s.strip_suffix("/openapi/v2") {
            s = stripped.trim_end_matches('/').to_string();
        } else if let Some(stripped) = s.strip_suffix("/v1") {
            s = stripped.trim_end_matches('/').to_string();
        } else {
            break;
        }
    }
    if s.is_empty() {
        "https://www.runninghub.cn".to_string()
    } else {
        s
    }
}

fn runninghub_host_header(origin: &str) -> Option<String> {
    let parsed = url::Url::parse(origin).ok()?;
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => Some(format!("{}:{}", host, port)),
        None => Some(host.to_string()),
    }
}

fn runninghub_image_url(origin: &str, uploaded: &str) -> String {
    let trimmed = uploaded.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return trimmed.to_string();
    }
    url::Url::parse_with_params(
        &format!("{}/view", origin),
        &[("filename", trimmed), ("type", "input")],
    )
    .map(|u| u.to_string())
    .unwrap_or_else(|_| format!("{}/view?filename={}&type=input", origin, trimmed))
}

fn parse_runninghub_webapp_spec(auth_code: &str) -> (String, String, String) {
    let mut parts = auth_code.trim().split(':');
    let webapp_id = parts.next().unwrap_or("").trim().to_string();
    let prompt_node = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1")
        .to_string();
    let image_node = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("2")
        .to_string();
    (webapp_id, prompt_node, image_node)
}

fn extract_json_id_str(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    } else if let Some(n) = v.as_i64() {
        return Some(n.to_string());
    } else if let Some(n) = v.as_u64() {
        return Some(n.to_string());
    }
    None
}

fn extract_runninghub_task_id(json: &Value) -> Option<String> {
    json.get("taskId")
        .and_then(extract_json_id_str)
        .or_else(|| {
            json.get("data")
                .and_then(|d| d.get("taskId"))
                .and_then(extract_json_id_str)
        })
}

fn extract_runninghub_output_urls(json: &Value) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let mut collect_items = |arr: &[Value]| {
        for item in arr {
            let candidate = item
                .as_str()
                .or_else(|| item.get("fileUrl").and_then(|v| v.as_str()))
                .or_else(|| item.get("url").and_then(|v| v.as_str()));
            if let Some(u) = candidate {
                let t = u.trim();
                if !t.is_empty() && !urls.iter().any(|x| x == t) {
                    urls.push(t.to_string());
                }
            }
        }
    };

    if let Some(arr) = json.get("results").and_then(|v| v.as_array()) {
        collect_items(arr);
    }
    if let Some(arr) = json.get("outputs").and_then(|v| v.as_array()) {
        collect_items(arr);
    }
    if let Some(data) = json.get("data") {
        if let Some(arr) = data.as_array() {
            collect_items(arr);
        } else {
            if let Some(arr) = data.get("results").and_then(|v| v.as_array()) {
                collect_items(arr);
            }
            if let Some(arr) = data.get("outputs").and_then(|v| v.as_array()) {
                collect_items(arr);
            }
        }
    }
    urls
}

fn extract_runninghub_error(json: &Value, fallback_text: &str) -> String {
    if let Some(msg) = json
        .get("errorMessage")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        return truncate(msg.trim(), 280);
    }
    if let Some(msg) = json
        .get("data")
        .and_then(|d| d.get("errorMessage"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        return truncate(msg.trim(), 280);
    }
    if let Some(msg) = json
        .get("data")
        .and_then(|d| d.get("failedReason"))
        .and_then(|f| f.get("exception_message").or_else(|| f.get("message")))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        return truncate(msg.trim(), 280);
    }
    if let Some(msg) = json
        .get("failedReason")
        .and_then(|f| f.as_str().or_else(|| f.get("exception_message").and_then(|v| v.as_str())))
        .filter(|s| !s.trim().is_empty())
    {
        return truncate(msg.trim(), 280);
    }
    if let Some(msg) = json
        .get("msg")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("success"))
    {
        return truncate(msg.trim(), 280);
    }
    extract_error_message(fallback_text)
}

async fn upload_runninghub_image(
    client: &Client,
    origin: &str,
    api_key: &str,
    filename: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<String> {
    let url = format!("{}/task/openapi/upload", origin);
    let base_part = Part::bytes(bytes.to_vec()).file_name(filename.to_string());
    let file_part = match base_part.mime_str(mime) {
        Ok(p) => p,
        Err(_) => Part::bytes(bytes.to_vec()).file_name(filename.to_string()),
    };
    let form = Form::new()
        .text("apiKey", api_key.to_string())
        .text("fileType", "input".to_string())
        .part("file", file_part);

    let mut req_builder = client
        .post(&url)
        .timeout(TIMEOUT_IMAGE_GEN)
        .bearer_auth(api_key)
        .multipart(form);
    if let Some(host) = runninghub_host_header(origin) {
        req_builder = req_builder.header(reqwest::header::HOST, host);
    }

    let resp = req_builder
        .send()
        .await
        .with_context(|| format!("RunningHub 上传参考图失败: {}", url))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "RunningHub 上传参考图失败 (HTTP {}): {}",
            status.as_u16(),
            extract_error_message(&text)
        ));
    }
    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("RunningHub 上传响应不是合法 JSON: {}", truncate(&text, 200)))?;
    if let Some(code) = json.get("code").and_then(|v| v.as_i64()) {
        if code != 0 {
            return Err(anyhow!(
                "RunningHub 上传参考图失败 (code {}): {}",
                code,
                extract_runninghub_error(&json, &text)
            ));
        }
    }

    let extracted = json
        .get("data")
        .and_then(|d| {
            d.get("fileName")
                .and_then(|v| v.as_str())
                .or_else(|| d.get("url").and_then(|v| v.as_str()))
                .or_else(|| d.as_str())
        })
        .or_else(|| json.get("fileName").and_then(|v| v.as_str()))
        .or_else(|| json.get("url").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            anyhow!(
                "RunningHub 上传成功但未返回文件名: {}",
                truncate(&text, 220)
            )
        })?;
    Ok(extracted.to_string())
}

async fn download_runninghub_results(client: &Client, urls: &[String]) -> Result<Vec<DecodedImage>> {
    let mut out = Vec::new();
    for img_url in urls {
        let bytes = download_image_bytes(client, img_url).await?;
        out.push(normalize_to_png_async(bytes).await?);
    }
    if out.is_empty() {
        return Err(anyhow!("RunningHub 未返回有效图片"));
    }
    Ok(out)
}

async fn run_runninghub_webapp_once(
    client: &Client,
    origin: &str,
    api_key: &str,
    auth_code: &str,
    prompt: &str,
    uploaded_refs: &[String],
) -> Result<Vec<DecodedImage>> {
    let (webapp_id, prompt_node_id, image_node_id) = parse_runninghub_webapp_spec(auth_code);
    if webapp_id.is_empty() {
        return Err(anyhow!("RunningHub WebApp ID 不能为空"));
    }

    let mut node_info_list = vec![json!({
        "nodeId": prompt_node_id,
        "fieldName": "prompt",
        "fieldValue": prompt,
    })];
    if let Some(first_ref) = uploaded_refs.first() {
        node_info_list.push(json!({
            "nodeId": image_node_id,
            "fieldName": "image",
            "fieldValue": first_ref,
        }));
    }

    let run_url = format!("{}/task/openapi/ai-app/run", origin);
    let body = json!({
        "apiKey": api_key,
        "webappId": webapp_id,
        "nodeInfoList": node_info_list,
    });
    let mut req_builder = client
        .post(&run_url)
        .timeout(TIMEOUT_IMAGE_GEN)
        .bearer_auth(api_key)
        .json(&body);
    if let Some(host) = runninghub_host_header(origin) {
        req_builder = req_builder.header(reqwest::header::HOST, host);
    }
    let resp = req_builder
        .send()
        .await
        .with_context(|| format!("RunningHub 提交 AI App 任务失败: {}", run_url))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "RunningHub AI App 提交失败 (HTTP {}): {}",
            status.as_u16(),
            extract_error_message(&text)
        ));
    }
    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("RunningHub 提交响应非 JSON: {}", truncate(&text, 220)))?;
    if let Some(code) = json.get("code").and_then(|v| v.as_i64()) {
        if code != 0 {
            return Err(anyhow!(
                "RunningHub AI App 提交失败 (code {}): {}",
                code,
                extract_runninghub_error(&json, &text)
            ));
        }
    }
    let task_id = extract_runninghub_task_id(&json)
        .ok_or_else(|| anyhow!("RunningHub 未返回 taskId: {}", truncate(&text, 220)))?;

    let poll_url = format!("{}/task/openapi/outputs", origin);
    let poll_body = json!({
        "apiKey": api_key,
        "taskId": task_id,
    });

    for attempt in 0..RUNNINGHUB_MAX_POLL_ATTEMPTS {
        tokio::time::sleep(runninghub_poll_delay(attempt)).await;
        let mut poll_req = client
            .post(&poll_url)
            .timeout(TIMEOUT_MODELS)
            .bearer_auth(api_key)
            .json(&poll_body);
        if let Some(host) = runninghub_host_header(origin) {
            poll_req = poll_req.header(reqwest::header::HOST, host);
        }
        let resp = match poll_req.send().await {
            Ok(r) => r,
            Err(_) => continue,
        };
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if status.is_server_error() {
            continue;
        }
        if !status.is_success() {
            return Err(anyhow!(
                "RunningHub 查询输出失败 (HTTP {}): {}",
                status.as_u16(),
                extract_error_message(&text)
            ));
        }
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let code = v.get("code").and_then(|c| c.as_i64());
        // 804: 运行中, 813: 排队中
        if matches!(code, Some(804) | Some(813)) {
            continue;
        }
        if let Some(c) = code {
            if c != 0 {
                return Err(anyhow!(
                    "RunningHub AI App 执行失败 (code {}): {}",
                    c,
                    extract_runninghub_error(&v, &text)
                ));
            }
        }
        let urls = extract_runninghub_output_urls(&v);
        if !urls.is_empty() {
            return download_runninghub_results(client, &urls).await;
        }
        if let Some(st) = v
            .get("data")
            .and_then(|d| d.get("taskStatus").or_else(|| d.get("status")))
            .and_then(|s| s.as_str())
        {
            let upper = st.to_ascii_uppercase();
            if matches!(upper.as_str(), "FAILED" | "ERROR" | "CANCELLED" | "CANCELED") {
                return Err(anyhow!(
                    "RunningHub AI App 执行失败: {}",
                    extract_runninghub_error(&v, &text)
                ));
            }
        }
    }

    Err(anyhow!("RunningHub AI App 生成超时，请稍后重试"))
}

fn runninghub_resolution_value(tier: &str) -> Option<&'static str> {
    match tier.trim().to_ascii_lowercase().as_str() {
        "1k" => Some("1k"),
        "2k" => Some("2k"),
        "4k" => Some("4k"),
        _ => None,
    }
}

fn extract_runninghub_route_spec(raw_model: &str) -> &str {
    let trimmed = raw_model.trim();
    // 兼容用户手动填写的「中文名 | 接口路径/完整URL」格式
    if let Some((_, right)) = trimmed.split_once('|') {
        let r = right.trim();
        if !r.is_empty() {
            return r;
        }
    }
    trimmed
}

fn resolve_runninghub_v2_slug(model: &str) -> (&str, bool) {
    let trimmed = extract_runninghub_route_spec(model);
    match trimmed.to_ascii_lowercase().as_str() {
        "nano-banana-pro" | "gemini-nano-banana-pro" => ("rhart-image-n-pro-official", true),
        "nano-banana-2" | "nano-banana-2-official" => ("rhart-image-n-g31-flash-official", false),
        "nano-banana-2-fast" | "nano-banana-2.1" => ("rhart-image-n-g31-flash", false),
        "nano-banana-v1" | "nano-banana" => ("rhart-image-v1-official", false),
        "flux-2-dev" | "flux.2-dev" => ("rhart-image/f-2-dev", true),
        "rhart-image-n-pro-official" => ("rhart-image-n-pro-official", true),
        _ => (trimmed, false),
    }
}

async fn run_runninghub_openapi_v2_once(
    client: &Client,
    origin: &str,
    api_key: &str,
    model: &str,
    req: &GenerateRequest,
    image_urls: &[String],
) -> Result<Vec<DecodedImage>> {
    let has_images = !image_urls.is_empty();
    let (resolved_slug, prefer_edit) = resolve_runninghub_v2_slug(model);
    let clean_slug = resolved_slug.trim();
    let is_full_url = clean_slug.starts_with("http://") || clean_slug.starts_with("https://");
    let stripped = clean_slug
        .trim_start_matches('/')
        .trim_start_matches("openapi/v2/");
    let explicit_action = is_full_url
        || stripped.ends_with("/text-to-image")
        || stripped.ends_with("/image-to-image")
        || stripped.ends_with("/edit");
    let primary_route = if is_full_url {
        clean_slug.to_string()
    } else if stripped.ends_with("/edit") || stripped.ends_with("/image-to-image") {
        // 若用户选了图生图/编辑端点但当前未传图（纯文生图），自动切对应 text-to-image
        if !has_images {
            let base = stripped
                .trim_end_matches("/edit")
                .trim_end_matches("/image-to-image");
            format!("{}/openapi/v2/{}/text-to-image", origin, base)
        } else {
            format!("{}/openapi/v2/{}", origin, stripped)
        }
    } else if stripped.ends_with("/text-to-image") {
        format!("{}/openapi/v2/{}", origin, stripped)
    } else if has_images {
        let action = if prefer_edit { "edit" } else { "image-to-image" };
        format!("{}/openapi/v2/{}/{}", origin, stripped, action)
    } else {
        format!("{}/openapi/v2/{}/text-to-image", origin, stripped)
    };

    let mut payload = json!({
        "prompt": req.prompt,
    });
    if let Some(obj) = payload.as_object_mut() {
        if has_images {
            obj.insert(
                "imageUrls".to_string(),
                Value::Array(image_urls.iter().cloned().map(Value::String).collect()),
            );
        }
        let explicit_aspect =
            (!req.aspect_ratio.trim().is_empty() && req.aspect_ratio.trim() != "auto")
                .then(|| req.aspect_ratio.trim().to_string());
        let aspect = explicit_aspect.or_else(|| {
            req.capture_bounds
                .as_ref()
                .map(|b| closest_aspect_ratio(b.width, b.height, GEMINI_ASPECT_RATIOS).to_string())
        });
        if let Some(ar) = aspect {
            obj.insert("aspectRatio".to_string(), Value::String(ar));
        }
        if let Some(res) = runninghub_resolution_value(&req.resolution_tier) {
            obj.insert("resolution".to_string(), Value::String(res.to_string()));
        }
    }

    let submit_to = |route: String| {
        let client = client.clone();
        let api_key = api_key.to_string();
        let origin = origin.to_string();
        let payload = payload.clone();
        async move {
            let mut req_builder = client
                .post(&route)
                .timeout(TIMEOUT_IMAGE_GEN)
                .bearer_auth(&api_key)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .json(&payload);
            if let Some(host) = runninghub_host_header(&origin) {
                req_builder = req_builder.header(reqwest::header::HOST, host);
            }
            let resp = req_builder
                .send()
                .await
                .with_context(|| format!("RunningHub 提交任务失败: {}", route))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            Ok::<(reqwest::StatusCode, String), anyhow::Error>((status, text))
        }
    };

    let (mut status, mut text) = submit_to(primary_route).await?;
    if has_images && !explicit_action && matches!(status.as_u16(), 404 | 405) {
        let fallback_action = if prefer_edit { "image-to-image" } else { "edit" };
        let fallback_route = format!("{}/openapi/v2/{}/{}", origin, stripped, fallback_action);
        let (st2, txt2) = submit_to(fallback_route).await?;
        status = st2;
        text = txt2;
    }

    if !status.is_success() {
        return Err(anyhow!(
            "RunningHub 生图提交失败 (HTTP {}): {}",
            status.as_u16(),
            extract_error_message(&text)
        ));
    }

    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("RunningHub 提交响应非 JSON: {}", truncate(&text, 220)))?;
    if let Some(code) = json.get("code").and_then(|c| c.as_i64()) {
        if code != 0 {
            return Err(anyhow!(
                "RunningHub 生图提交失败 (code {}): {}",
                code,
                extract_runninghub_error(&json, &text)
            ));
        }
    }
    if let Some(err_code) = json
        .get("errorCode")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty() && s.trim() != "0")
    {
        return Err(anyhow!(
            "RunningHub 生图提交失败 ({}): {}",
            err_code,
            extract_runninghub_error(&json, &text)
        ));
    }

    // 部分模型可能直接同步返回 results
    let immediate_urls = extract_runninghub_output_urls(&json);
    if !immediate_urls.is_empty() {
        return download_runninghub_results(client, &immediate_urls).await;
    }

    let task_id = extract_runninghub_task_id(&json)
        .ok_or_else(|| anyhow!("RunningHub 未返回 taskId: {}", truncate(&text, 220)))?;

    let query_url = format!("{}/openapi/v2/query", origin);
    let query_body = json!({ "taskId": task_id });

    for attempt in 0..RUNNINGHUB_MAX_POLL_ATTEMPTS {
        tokio::time::sleep(runninghub_poll_delay(attempt)).await;
        let mut poll_req = client
            .post(&query_url)
            .timeout(TIMEOUT_MODELS)
            .bearer_auth(api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&query_body);
        if let Some(host) = runninghub_host_header(origin) {
            poll_req = poll_req.header(reqwest::header::HOST, host);
        }
        let resp = match poll_req.send().await {
            Ok(r) => r,
            Err(_) => continue,
        };
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if status.is_server_error() {
            continue;
        }
        if !status.is_success() {
            return Err(anyhow!(
                "RunningHub 查询任务失败 (HTTP {}): {}",
                status.as_u16(),
                extract_error_message(&text)
            ));
        }
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let task_status = v
            .get("status")
            .and_then(|s| s.as_str())
            .or_else(|| v.get("data").and_then(|d| d.get("status")).and_then(|s| s.as_str()))
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();

        match task_status.as_str() {
            "SUCCESS" | "SUCCEEDED" => {
                let urls = extract_runninghub_output_urls(&v);
                if urls.is_empty() {
                    return Err(anyhow!(
                        "RunningHub 任务已完成但未返回图片链接: {}",
                        truncate(&text, 220)
                    ));
                }
                return download_runninghub_results(client, &urls).await;
            }
            "FAILED" | "ERROR" | "CANCELLED" | "CANCELED" => {
                return Err(anyhow!(
                    "RunningHub 生图失败: {}",
                    extract_runninghub_error(&v, &text)
                ));
            }
            _ => {
                let urls = extract_runninghub_output_urls(&v);
                if !urls.is_empty() && task_status.is_empty() {
                    return download_runninghub_results(client, &urls).await;
                }
            }
        }
    }

    Err(anyhow!("RunningHub 生成超时，请稍后重试"))
}

async fn generate_runninghub(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: &[(String, String, Vec<u8>)],
) -> Result<Vec<DecodedImage>> {
    let origin = normalize_runninghub_origin(&profile.base_url);
    let api_key = profile.api_key.trim().to_string();
    let count = req.count.clamp(1, 4) as usize;
    let is_webapp = !profile.auth_code.trim().is_empty();

    // 若存在参考图/画布原图，先上传一次，多张并发生成时复用上传结果
    let mut uploaded_refs: Vec<String> = Vec::new();
    for (fname, mime, bytes) in input_images {
        let uploaded = upload_runninghub_image(client, &origin, &api_key, fname, mime, bytes).await?;
        uploaded_refs.push(uploaded);
    }

    if is_webapp {
        let auth_code = profile.auth_code.trim().to_string();
        if count == 1 {
            return run_runninghub_webapp_once(
                client,
                &origin,
                &api_key,
                &auth_code,
                &req.prompt,
                &uploaded_refs,
            )
            .await;
        }
        let mut set = JoinSet::new();
        for _ in 0..count {
            let c = client.clone();
            let o = origin.clone();
            let k = api_key.clone();
            let a = auth_code.clone();
            let p = req.prompt.clone();
            let refs = uploaded_refs.clone();
            set.spawn(async move { run_runninghub_webapp_once(&c, &o, &k, &a, &p, &refs).await });
        }
        let mut out = Vec::new();
        let mut last_err: Option<anyhow::Error> = None;
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Ok(mut imgs)) => {
                    if let Some(first) = imgs.drain(..).next() {
                        out.push(first);
                    }
                }
                Ok(Err(e)) => last_err = Some(e),
                Err(e) => last_err = Some(anyhow!("RunningHub 并发任务异常: {}", e)),
            }
        }
        if out.is_empty() {
            return Err(last_err.unwrap_or_else(|| anyhow!("RunningHub 生成失败")));
        }
        return Ok(out);
    }

    let image_urls: Vec<String> = uploaded_refs
        .iter()
        .map(|r| runninghub_image_url(&origin, r))
        .collect();

    if count == 1 {
        return run_runninghub_openapi_v2_once(client, &origin, &api_key, model, req, &image_urls)
            .await;
    }

    let mut set = JoinSet::new();
    for _ in 0..count {
        let c = client.clone();
        let o = origin.clone();
        let k = api_key.clone();
        let m = model.to_string();
        let r = req.clone();
        let urls = image_urls.clone();
        set.spawn(async move { run_runninghub_openapi_v2_once(&c, &o, &k, &m, &r, &urls).await });
    }
    let mut out = Vec::new();
    let mut last_err: Option<anyhow::Error> = None;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(Ok(mut imgs)) => {
                if let Some(first) = imgs.drain(..).next() {
                    out.push(first);
                }
            }
            Ok(Err(e)) => last_err = Some(e),
            Err(e) => last_err = Some(anyhow!("RunningHub 并发任务异常: {}", e)),
        }
    }
    if out.is_empty() {
        return Err(last_err.unwrap_or_else(|| anyhow!("RunningHub 生成失败")));
    }
    Ok(out)
}

/// 从模型列表中挑一个适合做提示词润饰的对话模型
fn pick_chat_model_from_list(all_models: &[String]) -> Option<String> {
    let excluded = [
        "embedding", "whisper", "tts", "audio", "asr", "moderation", "transcribe", "realtime",
        "video", "sora", "veo", "kling", "rerank", "i2v", "t2v", "r2v", "v2v", "happywan",
        "happyhorse", "videoedit", "decision", "lingdt", "agentar",
        "image", "imagen", "dall-e", "dalle", "flux", "seedream", "seededit", "sdxl", "sd3",
        "stable-diffusion", "wan", "kolors", "ideogram", "midjourney", "recraft", "hidream",
        "kontext", "bagel", "banana", "cogview", "hunyuan",
    ];
    let candidates: Vec<&String> = all_models
        .iter()
        .filter(|m| {
            let lower = m.to_ascii_lowercase();
            !excluded.iter().any(|k| lower.contains(k))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let preferred = [
        "deepseek", "glm", "kimi", "gpt-4", "gpt-5", "qwen3", "qwen4", "minimax-m", "flash",
        "plus", "pro",
    ];
    for p in preferred {
        if let Some(m) = candidates.iter().find(|m| m.to_ascii_lowercase().contains(p)) {
            return Some((*m).clone());
        }
    }
    candidates.first().map(|m| (*m).to_string())
}

fn pick_chat_model(profile: &ProviderProfile) -> Option<String> {
    if let Some(m) = pick_chat_model_from_list(&profile.all_models) {
        return Some(m);
    }
    // 官方预设尚未拉取模型列表时的兜底
    if profile.api_key.trim().is_empty() || profile.base_url.trim().is_empty() {
        return None;
    }
    match (&profile.protocol, profile.preset_tag.as_str()) {
        (ProviderProtocol::OpenAiCompat, "openai") => Some("gpt-4o-mini".to_string()),
        (ProviderProtocol::Gemini, "gemini") => Some("gemini-2.0-flash".to_string()),
        _ => None,
    }
}

fn content_text(v: Option<&Value>) -> Option<String> {
    let v = v?;
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    if let Some(arr) = v.as_array() {
        let mut parts: Vec<String> = Vec::new();
        for p in arr {
            if let Some(s) = p.get("text").and_then(|t| t.as_str()) {
                parts.push(s.to_string());
            }
        }
        if !parts.is_empty() {
            return Some(parts.join(""));
        }
    }
    None
}

fn extract_chat_text(v: &Value) -> Option<String> {
    let choices = v
        .get("choices")
        .or_else(|| v.get("output").and_then(|o| o.get("choices")));
    for choice in choices?.as_array()? {
        if let Some(msg) = choice.get("message") {
            if let Some(s) = content_text(msg.get("content")) {
                if !s.trim().is_empty() {
                    return Some(s);
                }
            }
        }
        if let Some(s) = choice.get("text").and_then(|t| t.as_str()) {
            if !s.trim().is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn extract_gemini_text(v: &Value) -> Option<String> {
    for cand in v.get("candidates")?.as_array()? {
        if let Some(parts) = cand
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array())
        {
            let mut out = String::new();
            for part in parts {
                if let Some(t) = part.get("text").and_then(|t| t.as_str()) {
                    out.push_str(t);
                }
            }
            if !out.trim().is_empty() {
                return Some(out);
            }
        }
    }
    None
}

fn cleanup_polished(raw: &str) -> String {
    let mut s = raw.trim();
    if s.starts_with("```") {
        s = s
            .trim_start_matches("```")
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
            .trim();
        s = s.trim_end_matches("```").trim();
    }
    let prefixes = [
        "局部修改建议：",
        "局部修改建议:",
        "修改提示词：",
        "修改提示词:",
        "润色后的提示词：",
        "润色后的提示词:",
        "润色结果：",
        "润色结果:",
        "提示词：",
        "提示词:",
        "Prompt:",
        "Prompt：",
    ];
    for p in prefixes {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest.trim();
            break;
        }
    }
    let s = s.trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\'' | '`' | '“' | '”' | '「' | '」' | '《' | '》'
        )
    });
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 图生图 / 局部修图锁形保边约束：仅附加到发送给上游模型的提示词，避免重复拼接
pub fn apply_lock_shape_constraint(prompt: &str, has_input_image: bool, lock_shape: bool) -> String {
    let trimmed = prompt.trim();
    if !lock_shape || !has_input_image || trimmed.is_empty() {
        return trimmed.to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains("严格保持原图")
        || trimmed.contains("不缩放")
        || trimmed.contains("轮廓形状")
        || lower.contains("strictly preserve")
        || lower.contains("do not shift")
    {
        return trimmed.to_string();
    }
    let has_cjk = trimmed
        .chars()
        .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    if has_cjk {
        let sep = if trimmed.ends_with(['。', '！', '!', '；', ';']) {
            ""
        } else {
            "。"
        };
        format!(
            "{}{}严格保持原图轮廓、形状、位置、比例、原有画风、环境光影与四周边缘完全不变，不缩放、不平移、不裁切，不改动其他任何区域。",
            trimmed, sep
        )
    } else {
        let sep = if trimmed.ends_with(['.', '!', ';']) {
            " "
        } else {
            ". "
        };
        format!(
            "{}{}Strictly preserve the exact original geometry, silhouette, scale, position, art style, lighting, and border pixels; do not shift, zoom, crop, or alter any other region.",
            trimmed, sep
        )
    }
}

pub async fn polish_prompt(
    client: &Client,
    profile: &ProviderProfile,
    prompt: &str,
    target_model: &str,
    polish_model: &str,
    is_edit: bool,
    lock_shape: bool,
) -> Result<String> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("请先输入提示词"));
    }
    if profile.base_url.trim().is_empty() {
        return Err(anyhow!("请先在供应商设置中填写 Base URL"));
    }
    if profile.api_key.trim().is_empty() {
        return Err(anyhow!("请先在供应商设置中填写 API Key"));
    }
    if !profile.supports_text {
        return Err(anyhow!(
            "当前供应商未开启「支持文本」能力，请先在「供应商」中勾选"
        ));
    }
    let chat_model = if polish_model.trim().is_empty() {
        pick_chat_model(profile).ok_or_else(|| {
            anyhow!("当前供应商未指定 AI 润饰模型，请先在提示词输入框左下角选择")
        })?
    } else {
        polish_model.trim().to_string()
    };
    let target = if target_model.trim().is_empty() {
        "当前生图模型"
    } else {
        target_model.trim()
    };
    let system = if is_edit {
        let lock_clause = if lock_shape {
            "2) 必须明确约束“严格保持原图主体轮廓、形状、位置、比例、原有画风笔触、环境光影与四周边缘完全不变，不缩放、不平移、不裁切，不改动其他任何区域”；"
        } else {
            "2) 尽量保持原图画风、光影与未改动区域自然衔接；"
        };
        format!(
            "你是资深 Photoshop AI 局部修图提示词专家。用户会给你一段针对原图局部的修改指令，请润色成适合「{}」图生图/局部精确修改的指令。严格遵守：1) 采用直接修改指令式写法（只说明要改哪个部位及目标效果），不要重新编造或描述整张画面；{}3) 严禁擅自添加“写实摄影质感”“8K高清”“电影光影”“重新构图”“景深”等会破坏原图画风或引发重绘变形的词；4) 只输出最终提示词正文，严禁带“局部修改建议：”“提示词：”等任何前缀、引号、解释或分点；5) 控制在 110 字以内，语言与用户输入保持一致。",
            target, lock_clause
        )
    } else {
        format!(
            "你是资深 AI 绘画提示词编辑。用户会给你一段画面描述，请在不改变原意的前提下，润色成适合「{}」文生图的高质量提示词。要求：1) 保留用户指定的核心主体与元素，不添加冲突内容；2) 适当补充材质、光影、构图视角与氛围细节；3) 只输出润色后的提示词正文，严禁带任何前缀、解释、引号或分点；4) 控制在 120 字以内，语言与用户输入保持一致。",
            target
        )
    };

    let raw = match profile.protocol.clone() {
        ProviderProtocol::OpenAiCompat => {
            let url = openai_v1_url(&profile.base_url, "chat/completions");
            let body = json!({
                "model": chat_model,
                "messages": [
                    { "role": "system", "content": system },
                    { "role": "user", "content": trimmed }
                ],
                "stream": false
            });
            let resp = client
                .post(&url)
                .timeout(TIMEOUT_POLISH)
                .bearer_auth(profile.api_key.trim())
                .json(&body)
                .send()
                .await
                .with_context(|| format!("请求 AI 润饰接口失败: {}", url))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(anyhow!(
                    "AI 润饰失败 (HTTP {}): {}",
                    status.as_u16(),
                    extract_error_message(&text)
                ));
            }
            let v: Value = serde_json::from_str(&text)
                .with_context(|| format!("AI 润饰接口返回非 JSON: {}", truncate(&text, 200)))?;
            extract_chat_text(&v)
                .ok_or_else(|| anyhow!("AI 润饰接口未返回有效文本: {}", truncate(&text, 200)))?
        }
        ProviderProtocol::Gemini => {
            let base = normalize_base(&profile.base_url);
            let prefix = if base.ends_with("/v1beta") {
                base
            } else {
                format!("{}/v1beta", base)
            };
            let url = format!(
                "{}/models/{}:generateContent",
                prefix,
                chat_model.trim_start_matches("models/")
            );
            let body = json!({
                "contents": [{ "role": "user", "parts": [{ "text": format!("{}\n\n待润色描述：{}", system, trimmed) }] }]
            });
            let resp = client
                .post(&url)
                .timeout(TIMEOUT_POLISH)
                .header("x-goog-api-key", profile.api_key.trim())
                .bearer_auth(profile.api_key.trim())
                .json(&body)
                .send()
                .await
                .with_context(|| format!("请求 Gemini 润饰接口失败: {}", url))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(anyhow!(
                    "AI 润饰失败 (HTTP {}): {}",
                    status.as_u16(),
                    extract_error_message(&text)
                ));
            }
            let v: Value = serde_json::from_str(&text)
                .with_context(|| format!("AI 润饰接口返回非 JSON: {}", truncate(&text, 200)))?;
            extract_gemini_text(&v)
                .ok_or_else(|| anyhow!("AI 润饰接口未返回有效文本: {}", truncate(&text, 200)))?
        }
        ProviderProtocol::RunningHub | ProviderProtocol::SdWebUi => {
            return Err(anyhow!(
                "当前供应商仅支持图像生成，不支持文本/提示词润饰，请切换到其他文本供应商"
            ));
        }
    };

    let cleaned = cleanup_polished(&raw);
    if cleaned.is_empty() {
        return Err(anyhow!("AI 润饰返回为空"));
    }
    Ok(cleaned)
}

fn build_sd_webui_client(timeout: Duration) -> Result<Client> {
    // 本地/局域网 SD WebUI 强制直连 no_proxy，避免系统代理/Clash 劫持 127.0.0.1:7860
    Client::builder()
        .no_proxy()
        .timeout(timeout)
        .build()
        .context("构建本地 SD WebUI 直连客户端失败")
}

fn attach_sd_webui_auth(
    builder: reqwest::RequestBuilder,
    api_key: &str,
) -> reqwest::RequestBuilder {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return builder;
    }
    if let Some((user, pass)) = trimmed.split_once(':') {
        builder.basic_auth(user, Some(pass))
    } else {
        builder.bearer_auth(trimmed)
    }
}

fn normalize_sd_webui_base(raw: &str) -> String {
    let base = normalize_base(raw);
    if base.is_empty() {
        return "http://127.0.0.1:7860".to_string();
    }
    for suffix in ["/sdapi/v1", "/sdapi", "/v1"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            return stripped.trim_end_matches('/').to_string();
        }
    }
    base
}

async fn fetch_sd_webui_models(profile: &ProviderProfile) -> Result<Vec<String>> {
    let base = normalize_sd_webui_base(&profile.base_url);
    let url = format!("{}/sdapi/v1/sd-models", base);
    let sd_client = build_sd_webui_client(Duration::from_secs(15))?;
    let resp = attach_sd_webui_auth(sd_client.get(&url), &profile.api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "无法连接本地 SD WebUI ({})：请确认已启动 WebUI / Forge 并在启动参数中添加 --api（{}）",
                base,
                describe_reqwest_error(&e, Some(&url))
            )
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if status.as_u16() == 404 {
        return Err(anyhow!(
            "本地 SD WebUI 未开启 API 接口 (HTTP 404)：请在 webui-user.bat 的 COMMANDLINE_ARGS 中添加 --api 后重启"
        ));
    }
    if !status.is_success() {
        return Err(anyhow!(
            "拉取本地 SD 模型失败 (HTTP {}): {}",
            status.as_u16(),
            truncate(&text, 220)
        ));
    }
    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("本地 SD 模型列表返回非 JSON: {}", truncate(&text, 180)))?;
    let mut out = Vec::new();
    if let Some(arr) = json.as_array() {
        for item in arr {
            let name = item
                .get("title")
                .and_then(|v| v.as_str())
                .or_else(|| item.get("model_name").and_then(|v| v.as_str()))
                .or_else(|| item.get("name").and_then(|v| v.as_str()));
            if let Some(s) = name {
                push_unique_model(&mut out, s.to_string());
            }
        }
    }
    Ok(out)
}

/// 并发拉取本地 SD WebUI / Forge 的 LoRA、采样器、调度器、VAE 与放大算法资源
pub async fn fetch_sd_webui_resources(profile: &ProviderProfile) -> Result<SdWebUiResources> {
    let base = normalize_sd_webui_base(&profile.base_url);
    let sd_client = build_sd_webui_client(Duration::from_secs(15))?;
    let api_key = profile.api_key.clone();

    let get_json = |path: &'static str| {
        let client = sd_client.clone();
        let url = format!("{}{}", base, path);
        let key = api_key.clone();
        async move {
            let resp = attach_sd_webui_auth(client.get(&url), &key).send().await;
            match resp {
                Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
                Ok(r) if r.status().as_u16() == 404 => None,
                Ok(_) => None,
                Err(_) => None,
            }
        }
    };

    // 先探测可达性（用 /sdapi/v1/samplers 或 /sdapi/v1/loras 判断服务在线）
    let (loras_v, samplers_v, schedulers_v, vaes_v, upscalers_v) = tokio::join!(
        get_json("/sdapi/v1/loras"),
        get_json("/sdapi/v1/samplers"),
        get_json("/sdapi/v1/schedulers"),
        get_json("/sdapi/v1/sd-vae"),
        get_json("/sdapi/v1/upscalers"),
    );

    if loras_v.is_none()
        && samplers_v.is_none()
        && schedulers_v.is_none()
        && vaes_v.is_none()
        && upscalers_v.is_none()
    {
        return Err(anyhow!(
            "无法读取本地 SD WebUI 资源 ({})：请确认已启动 WebUI / Forge 并在启动参数中添加 --api",
            base
        ));
    }

    let mut loras = Vec::new();
    if let Some(arr) = loras_v.and_then(|v| v.as_array().cloned()) {
        for item in arr {
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(n) = name {
                let alias = item
                    .get("alias")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(n);
                if !loras.iter().any(|x: &SdLoraItem| x.name == n) {
                    loras.push(SdLoraItem {
                        name: n.to_string(),
                        alias: alias.to_string(),
                    });
                }
            }
        }
    }

    let mut samplers = Vec::new();
    if let Some(arr) = samplers_v.and_then(|v| v.as_array().cloned()) {
        for item in arr {
            if let Some(n) = item.get("name").and_then(|v| v.as_str()) {
                push_unique_model(&mut samplers, n.to_string());
            }
        }
    }

    let mut schedulers = Vec::new();
    if let Some(arr) = schedulers_v.and_then(|v| v.as_array().cloned()) {
        for item in arr {
            let label = item
                .get("label")
                .and_then(|v| v.as_str())
                .or_else(|| item.get("name").and_then(|v| v.as_str()));
            if let Some(n) = label {
                push_unique_model(&mut schedulers, n.to_string());
            }
        }
    }

    let mut vaes = Vec::new();
    if let Some(arr) = vaes_v.and_then(|v| v.as_array().cloned()) {
        for item in arr {
            let name = item
                .get("model_name")
                .and_then(|v| v.as_str())
                .or_else(|| item.get("name").and_then(|v| v.as_str()));
            if let Some(n) = name {
                push_unique_model(&mut vaes, n.to_string());
            }
        }
    }

    let mut upscalers = Vec::new();
    if let Some(arr) = upscalers_v.and_then(|v| v.as_array().cloned()) {
        for item in arr {
            if let Some(n) = item.get("name").and_then(|v| v.as_str()) {
                if n != "None" {
                    push_unique_model(&mut upscalers, n.to_string());
                }
            }
        }
    }

    Ok(SdWebUiResources {
        loras,
        samplers,
        schedulers,
        vaes,
        upscalers,
    })
}

/// 将勾选的 LoRA 注入到发送给 SD WebUI 的提示词中（若用户已手写同名 `<lora:xxx:...>` 则不重复注入）
fn inject_sd_loras_into_prompt(prompt: &str, loras: &[SdLoraSelection]) -> String {
    let mut out = prompt.trim().to_string();
    let lower_orig = out.to_ascii_lowercase();
    let mut appended = Vec::new();
    for lora in loras {
        let name = lora.name.trim();
        if name.is_empty() {
            continue;
        }
        let needle = format!("<lora:{}:", name.to_ascii_lowercase());
        if lower_orig.contains(&needle) {
            continue;
        }
        let w = if lora.weight.is_finite() {
            lora.weight.clamp(-2.0, 2.0)
        } else {
            0.8
        };
        let w_str = format!("{:.2}", w)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string();
        appended.push(format!("<lora:{}:{}>", name, if w_str.is_empty() { "0" } else { &w_str }));
    }
    if appended.is_empty() {
        return out;
    }
    if !out.is_empty() {
        out.push_str(", ");
    }
    out.push_str(&appended.join(" "));
    out
}

fn align_to_8(v: u32) -> u32 {
    ((v.max(64) + 4) / 8) * 8
}

fn compute_sd_dimensions(
    req: &GenerateRequest,
    input_images: &[(String, String, Vec<u8>)],
) -> (u32, u32) {
    let max_edge: u32 = match req.resolution_tier.trim() {
        "2K" => 1280,
        "4K" => 1536,
        _ => 1024,
    };
    if let Some((_, _, bytes)) = input_images.first() {
        if let Ok(img) = image::load_from_memory(bytes) {
            let (iw, ih) = (img.width().max(64), img.height().max(64));
            let longest = iw.max(ih);
            let scale = if longest > max_edge {
                max_edge as f64 / longest as f64
            } else if longest < 512 {
                512.0 / longest as f64
            } else {
                1.0
            };
            return (
                align_to_8((iw as f64 * scale).round() as u32),
                align_to_8((ih as f64 * scale).round() as u32),
            );
        }
    }
    let aspect = if !req.aspect_ratio.trim().is_empty() && req.aspect_ratio != "auto" {
        req.aspect_ratio.trim()
    } else {
        "1:1"
    };
    if let Some(sz) = compute_size_for_aspect(aspect, "1K") {
        if let Some((w, h)) = sz.split_once('x') {
            if let (Ok(wi), Ok(hi)) = (w.parse::<u32>(), h.parse::<u32>()) {
                return (align_to_8(wi), align_to_8(hi));
            }
        }
    }
    (1024, 1024)
}

async fn generate_sd_webui(
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: &[(String, String, Vec<u8>)],
) -> Result<Vec<DecodedImage>> {
    let base = normalize_sd_webui_base(&profile.base_url);
    let sd_client = build_sd_webui_client(TIMEOUT_IMAGE_GEN)?;
    let count = req.count.clamp(1, 4);
    let (width, height) = compute_sd_dimensions(req, input_images);
    let steps = req.steps.unwrap_or(24).clamp(1, 100);
    let cfg_scale = req.cfg_scale.unwrap_or(7.0).clamp(1.0, 20.0);
    let is_img2img = !input_images.is_empty();
    let url = if is_img2img {
        format!("{}/sdapi/v1/img2img", base)
    } else {
        format!("{}/sdapi/v1/txt2img", base)
    };

    let effective_prompt = inject_sd_loras_into_prompt(&req.prompt, &req.sd_loras);
    let seed = req.sd_seed.unwrap_or(-1);

    let mut payload = json!({
        "prompt": effective_prompt,
        "negative_prompt": req.negative_prompt.trim(),
        "width": width,
        "height": height,
        "steps": steps,
        "cfg_scale": cfg_scale,
        "seed": seed,
        "batch_size": count,
        "n_iter": 1,
        "save_images": false,
        "send_images": true,
    });

    if let Some(obj) = payload.as_object_mut() {
        let sampler = req.sd_sampler.trim();
        if !sampler.is_empty() {
            obj.insert("sampler_name".to_string(), json!(sampler));
        }
        let scheduler = req.sd_scheduler.trim();
        if !scheduler.is_empty() && !scheduler.eq_ignore_ascii_case("automatic") {
            obj.insert("scheduler".to_string(), json!(scheduler));
        }

        if is_img2img {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&input_images[0].2);
            obj.insert(
                "init_images".to_string(),
                Value::Array(vec![Value::String(b64)]),
            );
            let denoise = req.denoising_strength.unwrap_or(0.45).clamp(0.05, 1.0);
            obj.insert("denoising_strength".to_string(), json!(denoise));
            let resize_mode = req.sd_resize_mode.unwrap_or(0).min(3);
            obj.insert("resize_mode".to_string(), json!(resize_mode));
        } else if req.sd_hires_fix {
            let hr_scale = req.sd_hires_scale.unwrap_or(1.5).clamp(1.0, 4.0);
            let hr_denoise = req.sd_hires_denoising.unwrap_or(0.45).clamp(0.05, 1.0);
            let hr_upscaler = if req.sd_hires_upscaler.trim().is_empty() {
                "Latent"
            } else {
                req.sd_hires_upscaler.trim()
            };
            obj.insert("enable_hr".to_string(), json!(true));
            obj.insert("hr_scale".to_string(), json!(hr_scale));
            obj.insert("hr_upscaler".to_string(), json!(hr_upscaler));
            obj.insert("denoising_strength".to_string(), json!(hr_denoise));
            obj.insert("hr_second_pass_steps".to_string(), json!((steps / 2).max(10)));
        }

        let mut overrides = serde_json::Map::new();
        let clean_model = model.trim();
        if !clean_model.is_empty() && clean_model != "本地当前模型" {
            overrides.insert("sd_model_checkpoint".to_string(), json!(clean_model));
        }
        if let Some(clip) = req.sd_clip_skip {
            if (1..=12).contains(&clip) {
                overrides.insert("CLIP_stop_at_last_layers".to_string(), json!(clip));
            }
        }
        let vae = req.sd_vae.trim();
        if !vae.is_empty() && !vae.eq_ignore_ascii_case("automatic") {
            overrides.insert("sd_vae".to_string(), json!(vae));
        }
        if !overrides.is_empty() {
            obj.insert("override_settings".to_string(), Value::Object(overrides));
            obj.insert("override_settings_restore_afterwards".to_string(), json!(false));
        }
    }

    let resp = attach_sd_webui_auth(sd_client.post(&url).json(&payload), &profile.api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "无法连接本地 SD WebUI ({})：请确认已启动并开启 --api（{}）",
                base,
                describe_reqwest_error(&e, Some(&url))
            )
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if status.as_u16() == 404 {
        return Err(anyhow!(
            "本地 SD WebUI 未开启 API 接口 (HTTP 404)：请在启动参数中添加 --api 后重启"
        ));
    }
    if !status.is_success() {
        return Err(anyhow!(
            "本地 SD WebUI 生图失败 (HTTP {}): {}",
            status.as_u16(),
            extract_error_message(&text)
        ));
    }

    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("本地 SD WebUI 响应非 JSON: {}", truncate(&text, 220)))?;
    let mut out = Vec::new();
    if let Some(arr) = json.get("images").and_then(|v| v.as_array()) {
        for item in arr.iter().take(count as usize) {
            if let Some(b64) = item.as_str() {
                let raw = decode_base64_image(b64)?;
                out.push(normalize_to_png_async(raw).await?);
            }
        }
    }
    if out.is_empty() {
        return Err(anyhow!(
            "本地 SD WebUI 未返回图片数据: {}",
            truncate(&text, 220)
        ));
    }
    Ok(out)
}

fn decode_base64_image(s: &str) -> Result<Vec<u8>> {
    let trimmed = s.trim();
    let payload = match trimmed.find("base64,") {
        Some(idx) => &trimmed[idx + 7..],
        None => trimmed,
    };
    let clean: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&clean)
        .context("无法解码 Base64 图像数据")?;
    Ok(bytes)
}

/// 极速解析标准 PNG IHDR 宽高（仅检查前 24 字节，耗时 < 10μs，避免整图解压与重编码）
pub fn png_dimensions_fast(raw: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if raw.len() < 24 || raw[..8] != PNG_SIG {
        return None;
    }
    let ihdr_len = u32::from_be_bytes([raw[8], raw[9], raw[10], raw[11]]);
    if ihdr_len < 13 || &raw[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([raw[16], raw[17], raw[18], raw[19]]);
    let height = u32::from_be_bytes([raw[20], raw[21], raw[22], raw[23]]);
    if width == 0 || height == 0 || width > 65536 || height > 65536 {
        return None;
    }
    Some((width, height))
}

pub fn normalize_to_png(raw: Vec<u8>) -> Result<DecodedImage> {
    // 零拷贝透传：若上游已经是合法 PNG，直接复用原始字节，跳过数秒的解压+慢速重压缩，且不膨胀体积
    if let Some((width, height)) = png_dimensions_fast(&raw) {
        return Ok(DecodedImage {
            png_bytes: raw,
            width,
            height,
        });
    }
    let img = image::load_from_memory(&raw).context("无法解析返回的图片字节流")?;
    let width = img.width();
    let height = img.height();
    let rgba = img.to_rgba8();
    let mut png_bytes = Vec::with_capacity((width as usize * height as usize).min(4 * 1024 * 1024));
    let encoder =
        PngEncoder::new_with_quality(&mut png_bytes, CompressionType::Fast, FilterType::Sub);
    encoder.write_image(rgba.as_raw(), width, height, image::ExtendedColorType::Rgba8)?;
    Ok(DecodedImage {
        png_bytes,
        width,
        height,
    })
}

async fn normalize_to_png_async(raw: Vec<u8>) -> Result<DecodedImage> {
    if let Some((width, height)) = png_dimensions_fast(&raw) {
        return Ok(DecodedImage {
            png_bytes: raw,
            width,
            height,
        });
    }
    tokio::task::spawn_blocking(move || normalize_to_png(raw))
        .await
        .map_err(|e| anyhow!("图片转码任务异常: {}", e))?
}

fn extract_error_message(text: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        if let Some(msg) = v
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
        {
            return truncate(msg, 280);
        }
        if let Some(msg) = v.get("message").and_then(|m| m.as_str()) {
            return truncate(msg, 280);
        }
    }
    truncate(text, 280)
}

fn truncate(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn balance_origin(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if let Ok(parsed) = reqwest::Url::parse(trimmed) {
        if let Some(host) = parsed.host_str() {
            let mut origin = format!("{}://{}", parsed.scheme(), host);
            if let Some(port) = parsed.port() {
                origin.push_str(&format!(":{}", port));
            }
            return origin;
        }
    }
    trimmed.to_string()
}

fn json_str_or_num(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    } else if let Some(n) = v.as_i64() {
        return Some(n.to_string());
    } else if let Some(n) = v.as_u64() {
        return Some(n.to_string());
    } else if let Some(n) = v.as_f64() {
        if n.is_finite() {
            return Some(format!("{:.2}", n));
        }
    }
    None
}

fn currency_symbol(code: &str) -> &'static str {
    match code.trim().to_ascii_uppercase().as_str() {
        "CNY" | "RMB" => "¥",
        "USD" => "$",
        "EUR" => "€",
        _ => "",
    }
}

fn format_money_compact(val: &str, currency: &str) -> String {
    let sym = currency_symbol(currency);
    let trimmed = val.trim();
    if let Ok(num) = trimmed.parse::<f64>() {
        if num.is_finite() {
            let formatted = format!("{:.2}", num);
            return if sym.is_empty() && !currency.trim().is_empty() {
                format!("{} {}", formatted, currency.trim().to_ascii_uppercase())
            } else {
                format!("{}{}", sym, formatted)
            };
        }
    }
    if sym.is_empty() {
        trimmed.to_string()
    } else {
        format!("{}{}", sym, trimmed)
    }
}

fn format_coins_compact(val: &str) -> String {
    let trimmed = val.trim();
    if let Ok(n) = trimmed.parse::<i64>() {
        // 千分位格式化，提升可读性
        let negative = n < 0;
        let digits = n.unsigned_abs().to_string();
        let mut out = String::new();
        for (i, ch) in digits.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        let formatted: String = out.chars().rev().collect();
        return if negative {
            format!("-{}", formatted)
        } else {
            formatted
        };
    }
    trimmed.to_string()
}

fn format_rate_compact(rate: f64) -> String {
    if (rate - rate.round()).abs() < 1e-6 {
        format!("{:.0}", rate.round())
    } else {
        let s = format!("{:.2}", rate);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// 读取 NewAPI / OneAPI 中转站（如 Tokeness）的公开 `/api/status` 人民币汇率（usd_exchange_rate / price）
async fn fetch_relay_cny_rate(client: &Client, origin: &str) -> Option<f64> {
    let url = format!("{}/api/status", origin);
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().await.ok()?;
    let data = v.get("data").unwrap_or(&v);
    let rate = data
        .get("usd_exchange_rate")
        .or_else(|| data.get("price"))
        .and_then(|x| x.as_f64())?;
    if rate.is_finite() && rate > 1.0 && rate <= 100.0 {
        Some(rate)
    } else {
        None
    }
}

fn format_relay_balance(
    remain_usd: f64,
    total_usd: Option<f64>,
    used_usd: Option<f64>,
    cny_rate: Option<f64>,
) -> (String, String) {
    if let Some(rate) = cny_rate {
        let remain_cny = remain_usd * rate;
        let mut detail = format!("≈ ${:.2}（汇率 1:{}）", remain_usd, format_rate_compact(rate));
        if let (Some(t), Some(u)) = (total_usd, used_usd) {
            detail.push_str(&format!(" · 总额 ¥{:.2} · 已用 ¥{:.2}", t * rate, u * rate));
        } else if let Some(t) = total_usd {
            detail.push_str(&format!(" · 总额 ¥{:.2}", t * rate));
        }
        (format!("¥{:.2}", remain_cny), detail)
    } else {
        let detail = match (total_usd, used_usd) {
            (Some(t), Some(u)) => format!("总额度 ${:.2} · 已用 ${:.2}", t, u),
            _ => String::new(),
        };
        (format!("${:.2}", remain_usd), detail)
    }
}

/// 统一查询各供应商余额 / 账户状态（RunningHub、DeepSeek、硅基流动、Kimi、小米 MiMo、NewAPI/OneAPI 中转、本地 SD 等）
pub async fn fetch_provider_balance(
    client: &Client,
    profile: &ProviderProfile,
) -> Result<ProviderBalance> {
    let checked_at = Utc::now().to_rfc3339();
    if profile.protocol == ProviderProtocol::SdWebUi {
        let base = normalize_sd_webui_base(&profile.base_url);
        return Ok(ProviderBalance {
            supported: true,
            summary: "本地免费".to_string(),
            detail: format!("本机部署 · {}", base),
            checked_at,
        });
    }

    let tag = profile.preset_tag.trim().to_ascii_lowercase();
    let lower_url = profile.base_url.trim().to_ascii_lowercase();
    let is_runninghub = profile.protocol == ProviderProtocol::RunningHub
        || tag == "runninghub"
        || lower_url.contains("runninghub.cn")
        || lower_url.contains("runninghub.ai");
    let is_deepseek = tag == "deepseek" || lower_url.contains("deepseek.com");
    let is_siliconflow = tag == "siliconflow" || lower_url.contains("siliconflow.");
    let is_moonshot = tag == "moonshot" || lower_url.contains("moonshot.");
    let is_mimo = tag == "mimo" || lower_url.contains("xiaomimimo.com");

    // 已知官方暂不开放 API Key 余额接口的渠道直接返回不支持，避免无效网络请求
    let known_unsupported = profile.protocol == ProviderProtocol::Gemini
        || matches!(
            tag.as_str(),
            "openai" | "gemini" | "dashscope" | "ark" | "bigmodel" | "hunyuan" | "minimax" | "longcat"
        )
        || lower_url.contains("api.openai.com")
        || lower_url.contains("googleapis.com")
        || lower_url.contains("dashscope.aliyuncs.com")
        || lower_url.contains("volces.com")
        || lower_url.contains("bigmodel.cn")
        || lower_url.contains("hunyuan.cloud.tencent.com")
        || lower_url.contains("minimaxi.com")
        || lower_url.contains("minimax.chat")
        || lower_url.contains("longcat.chat");

    if known_unsupported
        && !is_runninghub
        && !is_deepseek
        && !is_siliconflow
        && !is_moonshot
        && !is_mimo
    {
        return Ok(ProviderBalance {
            supported: false,
            summary: "该平台暂不支持 API 查余额".to_string(),
            detail: "可点击「官网」在官方控制台查看余额与账单".to_string(),
            checked_at,
        });
    }

    let key = profile.api_key.trim();
    if key.is_empty() {
        return Err(anyhow!("请先填写 API Key 再查询余额"));
    }

    let timeout = Duration::from_secs(18);

    // 1. RunningHub: POST /uc/openapi/accountStatus
    if is_runninghub {
        let origin = normalize_runninghub_origin(&profile.base_url);
        let url = format!("{}/uc/openapi/accountStatus", origin);
        let mut req = client
            .post(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .json(&json!({ "apikey": key }));
        if let Some(host) = runninghub_host_header(&origin) {
            req = req.header("Host", host);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("请求 RunningHub 余额接口失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "RunningHub 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("RunningHub 余额返回非 JSON: {}", truncate(&text, 240)))?;
        if let Some(code) = v.get("code").and_then(|c| c.as_i64()) {
            if code != 0 {
                let msg = v
                    .get("msg")
                    .or_else(|| v.get("message"))
                    .and_then(|m| m.as_str())
                    .unwrap_or("未知错误");
                return Err(anyhow!("RunningHub 查询余额失败 (code={}): {}", code, msg));
            }
        }
        let data = v.get("data").unwrap_or(&v);
        let coins = data.get("remainCoins").and_then(json_str_or_num);
        let point = data.get("remainPoint").and_then(json_str_or_num);
        let money = data.get("remainMoney").and_then(json_str_or_num);
        let currency = data
            .get("currency")
            .and_then(|c| c.as_str())
            .unwrap_or("CNY");
        let tasks = data.get("currentTaskCounts").and_then(json_str_or_num);
        let api_type = data
            .get("apiType")
            .and_then(|s| s.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut parts = Vec::new();
        if let Some(c) = coins {
            parts.push(format!("{} RH币", format_coins_compact(&c)));
        } else if let Some(p) = point {
            parts.push(format!("{} 积分", p));
        }
        if let Some(m) = money {
            parts.push(format_money_compact(&m, currency));
        }
        let summary = if parts.is_empty() {
            "查询成功（无余额字段）".to_string()
        } else {
            parts.join(" · ")
        };

        let mut details = Vec::new();
        if let Some(t) = tasks {
            details.push(format!("运行中任务 {}", t));
        }
        if let Some(at) = api_type {
            details.push(format!("类型 {}", at));
        }
        return Ok(ProviderBalance {
            supported: true,
            summary,
            detail: details.join(" · "),
            checked_at,
        });
    }

    let origin = balance_origin(&profile.base_url);
    if origin.is_empty() {
        return Err(anyhow!("请先填写接口地址"));
    }

    // 2. DeepSeek: GET /user/balance
    if is_deepseek {
        let url = format!("{}/user/balance", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求 DeepSeek 余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "DeepSeek 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("DeepSeek 余额返回非 JSON: {}", truncate(&text, 240)))?;
        let mut summaries = Vec::new();
        let mut details = Vec::new();
        if let Some(infos) = v.get("balance_infos").and_then(|b| b.as_array()) {
            for info in infos {
                let cur = info.get("currency").and_then(|c| c.as_str()).unwrap_or("CNY");
                if let Some(total) = info.get("total_balance").and_then(json_str_or_num) {
                    summaries.push(format_money_compact(&total, cur));
                }
                let granted = info.get("granted_balance").and_then(json_str_or_num);
                let topped = info.get("topped_up_balance").and_then(json_str_or_num);
                if granted.is_some() || topped.is_some() {
                    details.push(format!(
                        "充值 {} / 赠金 {}",
                        format_money_compact(topped.as_deref().unwrap_or("0"), cur),
                        format_money_compact(granted.as_deref().unwrap_or("0"), cur)
                    ));
                }
            }
        }
        let summary = if summaries.is_empty() {
            if v.get("is_available").and_then(|b| b.as_bool()) == Some(false) {
                "余额不足".to_string()
            } else {
                "查询成功".to_string()
            }
        } else {
            summaries.join(" · ")
        };
        return Ok(ProviderBalance {
            supported: true,
            summary,
            detail: details.join("；"),
            checked_at,
        });
    }

    // 3. SiliconFlow / 硅基流动: GET /v1/user/info
    if is_siliconflow {
        let url = format!("{}/v1/user/info", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求硅基流动余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "硅基流动查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("硅基流动余额返回非 JSON: {}", truncate(&text, 240)))?;
        let data = v.get("data").unwrap_or(&v);
        let total = data
            .get("totalBalance")
            .or_else(|| data.get("balance"))
            .and_then(json_str_or_num)
            .unwrap_or_else(|| "0.00".to_string());
        let charge = data.get("chargeBalance").and_then(json_str_or_num);
        let gift = data.get("balance").and_then(json_str_or_num);
        let mut details = Vec::new();
        if let Some(c) = charge {
            details.push(format!("充值 {}", format_money_compact(&c, "CNY")));
        }
        if let Some(g) = gift {
            details.push(format!("赠金 {}", format_money_compact(&g, "CNY")));
        }
        return Ok(ProviderBalance {
            supported: true,
            summary: format_money_compact(&total, "CNY"),
            detail: details.join(" / "),
            checked_at,
        });
    }

    // 4. Moonshot / Kimi: GET /v1/users/me/balance
    if is_moonshot {
        let url = format!("{}/v1/users/me/balance", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求 Moonshot 余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "Moonshot 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("Moonshot 余额返回非 JSON: {}", truncate(&text, 240)))?;
        let data = v.get("data").unwrap_or(&v);
        let avail = data
            .get("available_balance")
            .and_then(json_str_or_num)
            .unwrap_or_else(|| "0.00".to_string());
        let cash = data.get("cash_balance").and_then(json_str_or_num);
        let voucher = data.get("voucher_balance").and_then(json_str_or_num);
        let mut details = Vec::new();
        if let Some(c) = cash {
            details.push(format!("现金 {}", format_money_compact(&c, "CNY")));
        }
        if let Some(vc) = voucher {
            details.push(format!("代金券 {}", format_money_compact(&vc, "CNY")));
        }
        return Ok(ProviderBalance {
            supported: true,
            summary: format_money_compact(&avail, "CNY"),
            detail: details.join(" / "),
            checked_at,
        });
    }

    // 4.5 小米 MiMo: 按量计费 GET /v1/platform/balance 或订阅套餐 GET /v1/platform/token_plan
    if is_mimo {
        let is_token_plan = key.starts_with("tp-") || lower_url.contains("token-plan");
        if is_token_plan {
            let url = format!("{}/v1/platform/token_plan", origin);
            let resp = client
                .get(&url)
                .timeout(timeout)
                .bearer_auth(key)
                .send()
                .await
                .with_context(|| format!("请求小米 MiMo Token Plan 余额失败: {}", url))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(anyhow!(
                    "小米 MiMo 查询套餐余量失败 HTTP {}: {}",
                    status.as_u16(),
                    truncate(&text, 240)
                ));
            }
            let v: Value = serde_json::from_str(&text)
                .with_context(|| format!("小米 MiMo 返回非 JSON: {}", truncate(&text, 240)))?;
            let plan = v
                .get("plan_code")
                .and_then(|s| s.as_str())
                .unwrap_or("套餐")
                .to_ascii_uppercase();
            let quota = v.get("quota");
            let total = quota.and_then(|q| q.get("total_credits")).and_then(|x| x.as_f64()).unwrap_or(0.0);
            let remain = quota.and_then(|q| q.get("remaining_credits")).and_then(|x| x.as_f64()).unwrap_or(0.0);
            let pct = if total > 0.0 {
                (remain / total * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let end_at = v
                .get("period")
                .and_then(|p| p.get("end_at"))
                .and_then(|s| s.as_str())
                .map(|s| s.chars().take(10).collect::<String>());
            let mut detail = format!("剩余 {:.0} / {:.0} credits", remain, total);
            if let Some(end) = end_at.filter(|s| !s.is_empty()) {
                detail.push_str(&format!(" · 周期至 {}", end));
            }
            return Ok(ProviderBalance {
                supported: true,
                summary: format!("{} 剩 {:.1}%", plan, pct),
                detail,
                checked_at,
            });
        }

        let url = format!("{}/v1/platform/balance", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求小米 MiMo 余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "小米 MiMo 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("小米 MiMo 余额返回非 JSON: {}", truncate(&text, 240)))?;
        let mut summaries = Vec::new();
        let mut details = Vec::new();
        if let Some(infos) = v.get("balance_infos").and_then(|b| b.as_array()) {
            for info in infos {
                let cur = info.get("currency").and_then(|c| c.as_str()).unwrap_or("CNY");
                let total = info
                    .get("total_available")
                    .or_else(|| info.get("total_balance"))
                    .and_then(json_str_or_num);
                if let Some(t) = total {
                    summaries.push(format_money_compact(&t, cur));
                }
                let mut sub = Vec::new();
                if let Some(cash) = info.get("cash_balance").and_then(json_str_or_num) {
                    sub.push(format!("现金 {}", format_money_compact(&cash, cur)));
                }
                if let Some(gift) = info.get("gift_balance").and_then(json_str_or_num) {
                    sub.push(format!("赠金 {}", format_money_compact(&gift, cur)));
                }
                if let Some(credit) = info.get("credit_available").and_then(json_str_or_num) {
                    if credit.parse::<f64>().unwrap_or(0.0) > 0.0 {
                        sub.push(format!("授信 {}", format_money_compact(&credit, cur)));
                    }
                }
                if !sub.is_empty() {
                    details.push(sub.join(" / "));
                }
            }
        }
        let summary = if summaries.is_empty() {
            if v.get("is_available").and_then(|b| b.as_bool()) == Some(false) {
                "余额不足".to_string()
            } else {
                "查询成功".to_string()
            }
        } else {
            summaries.join(" · ")
        };
        return Ok(ProviderBalance {
            supported: true,
            summary,
            detail: details.join("；"),
            checked_at,
        });
    }

    // 5. OpenAI 兼容中转（NewAPI / OneAPI / Tokeness 等）通用尝试
    // 仅当接口明确返回 404/405/501 或 200 无余额字段时才判定 supported=false；
    // 网络超时、代理抖动、401/403 鉴权、429 限流或 5xx 异常一律返回 Err（可重试），绝不误报“不支持查余额”
    let is_tokeness = tag == "tokeness" || lower_url.contains("tokeness.");
    let mut transient_err: Option<String> = None;

    // 5a: /v1/dashboard/billing/subscription + /v1/dashboard/billing/usage
    let sub_url = format!("{}/v1/dashboard/billing/subscription", origin);
    match client
        .get(&sub_url)
        .timeout(timeout)
        .bearer_auth(key)
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                if let Ok(sub_val) = resp.json::<Value>().await {
                    let hard_limit = sub_val
                        .get("hard_limit_usd")
                        .or_else(|| sub_val.get("system_hard_limit_usd"))
                        .and_then(|x| x.as_f64());
                    if let Some(limit) = hard_limit {
                        if limit >= 100_000_000.0 {
                            return Ok(ProviderBalance {
                                supported: true,
                                summary: "无限额度".to_string(),
                                detail: "中转令牌未设上限".to_string(),
                                checked_at,
                            });
                        }
                        let end_date = (Utc::now() + chrono::Duration::days(1))
                            .format("%Y-%m-%d")
                            .to_string();
                        let usage_url = format!(
                            "{}/v1/dashboard/billing/usage?start_date=2000-01-01&end_date={}",
                            origin, end_date
                        );
                        let used_usd = match client
                            .get(&usage_url)
                            .timeout(timeout)
                            .bearer_auth(key)
                            .send()
                            .await
                        {
                            Ok(u_resp) if u_resp.status().is_success() => u_resp
                                .json::<Value>()
                                .await
                                .ok()
                                .and_then(|u| u.get("total_usage").and_then(|x| x.as_f64()))
                                .map(|cents| cents / 100.0),
                            _ => None,
                        };
                        if let Some(used) = used_usd {
                            let remain = (limit - used).max(0.0);
                            let cny_rate = fetch_relay_cny_rate(client, &origin).await;
                            let (summary, detail) =
                                format_relay_balance(remain, Some(limit), Some(used), cny_rate);
                            return Ok(ProviderBalance {
                                supported: true,
                                summary,
                                detail,
                                checked_at,
                            });
                        }
                        let cny_rate = fetch_relay_cny_rate(client, &origin).await;
                        let (summary, detail) = if let Some(rate) = cny_rate {
                            (
                                format!("总额 ¥{:.2}", limit * rate),
                                format!(
                                    "≈ ${:.2}（汇率 1:{}）· 未返回已用明细",
                                    limit,
                                    format_rate_compact(rate)
                                ),
                            )
                        } else {
                            (format!("总额度 ${:.2}", limit), "未返回已用明细".to_string())
                        };
                        return Ok(ProviderBalance {
                            supported: true,
                            summary,
                            detail,
                            checked_at,
                        });
                    }
                }
            } else {
                let code = status.as_u16();
                if matches!(code, 401 | 403) {
                    transient_err = Some(format!("余额接口鉴权失败 (HTTP {})，请检查 API Key", code));
                } else if code == 429 || (status.is_server_error() && code != 501) {
                    transient_err = Some(format!("余额接口暂时繁忙或不可用 (HTTP {})，请重试", code));
                } else if is_tokeness && !matches!(code, 404 | 405 | 501) {
                    transient_err = Some(format!("Tokeness 余额查询失败 (HTTP {})", code));
                }
            }
        }
        Err(e) => {
            transient_err = Some(format!("请求余额接口超时或网络异常: {}", e));
        }
    }

    // 5b: /dashboard/billing/credit_grants
    let grants_url = format!("{}/dashboard/billing/credit_grants", origin);
    match client
        .get(&grants_url)
        .timeout(timeout)
        .bearer_auth(key)
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(avail) = v.get("total_available").and_then(|x| x.as_f64()) {
                        let granted = v.get("total_granted").and_then(|x| x.as_f64());
                        let used = v.get("total_used").and_then(|x| x.as_f64());
                        let cny_rate = fetch_relay_cny_rate(client, &origin).await;
                        let (summary, detail) =
                            format_relay_balance(avail, granted, used, cny_rate);
                        return Ok(ProviderBalance {
                            supported: true,
                            summary,
                            detail,
                            checked_at,
                        });
                    }
                }
            } else if transient_err.is_none() {
                let code = status.as_u16();
                if matches!(code, 401 | 403) {
                    transient_err = Some(format!("余额接口鉴权失败 (HTTP {})，请检查 API Key", code));
                } else if code == 429 || (status.is_server_error() && code != 501) {
                    transient_err = Some(format!("余额接口暂时繁忙或不可用 (HTTP {})，请重试", code));
                }
            }
        }
        Err(e) => {
            if transient_err.is_none() {
                transient_err = Some(format!("请求余额接口超时或网络异常: {}", e));
            }
        }
    }

    if let Some(err_msg) = transient_err {
        return Err(anyhow!(err_msg));
    }
    if is_tokeness {
        return Err(anyhow!("Tokeness 余额接口未返回有效额度，请点击刷新重试"));
    }

    Ok(ProviderBalance {
        supported: false,
        summary: "该渠道暂不支持 API 查余额".to_string(),
        detail: "该接口未提供标准余额查询端点，可在官网查看".to_string(),
        checked_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageFormat;
    use std::io::Cursor;

    #[test]
    fn test_openai_url_join() {
        assert_eq!(
            openai_v1_url("https://api.openai.com/v1", "models"),
            "https://api.openai.com/v1/models"
        );
        assert_eq!(
            openai_v1_url("https://relay.example.com/", "images/generations"),
            "https://relay.example.com/v1/images/generations"
        );
        assert_eq!(
            openai_v1_url("https://ark.cn-beijing.volces.com/api/v3", "images/generations"),
            "https://ark.cn-beijing.volces.com/api/v3/images/generations"
        );
        assert_eq!(
            openai_v1_url("https://open.bigmodel.cn/api/paas/v4", "chat/completions"),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
    }

    #[test]
    fn test_image_model_detection() {
        assert!(is_likely_image_model("qwen-image-2.0"));
        assert!(is_likely_image_model("wan2.6-t2i"));
        assert!(is_likely_image_model("gpt-image-1"));
        assert!(is_likely_image_model("gemini-2.5-flash-image-preview"));
        assert!(!is_likely_image_model("text-embedding-3-large"));
        assert!(!is_likely_image_model("whisper-1"));
        assert!(!is_likely_image_model("wan2.7-i2v"));
        assert!(!is_likely_image_model("wan2.7-t2v"));
        assert!(!is_likely_image_model("wan2.7-r2v"));
        // Tokeness & RunningHub 生图模型
        assert!(is_likely_image_model("rhart-image-n-pro-official"));
        assert!(is_likely_image_model("rhart-image-g-2-official"));
        assert!(is_likely_image_model("jimeng-4.0"));
        assert!(is_likely_image_model("muse-image-pro"));
        assert!(is_likely_image_model("grok-2-image"));
        assert!(is_likely_image_model("gpt-4o-image"));
        assert!(is_likely_image_model("sora_image"));
        // 视频模型仍应排除
        assert!(!is_likely_image_model("sora-2"));
        assert!(!is_likely_image_model("kling-v2"));
    }

    #[test]
    fn test_extract_model_ids_from_json() {
        // 1. OpenAI 标准 data[].id
        let openai: Value = serde_json::from_str(
            r#"{"object":"list","data":[{"id":"gpt-image-1"},{"id":"gpt-4o-mini"},{"id":"gpt-image-1"}]}"#,
        )
        .unwrap();
        assert_eq!(
            extract_model_ids_from_json(&openai),
            vec!["gpt-image-1".to_string(), "gpt-4o-mini".to_string()]
        );

        // 2. Tokeness / New-API /api/pricing 的 data[].model_name
        let pricing: Value = serde_json::from_str(
            r#"{"success":true,"data":[{"model_name":"gpt-4o-image"},{"model_name":"sora_image"},{"model_name":"deepseek-chat"}]}"#,
        )
        .unwrap();
        assert_eq!(
            extract_model_ids_from_json(&pricing),
            vec![
                "gpt-4o-image".to_string(),
                "sora_image".to_string(),
                "deepseek-chat".to_string()
            ]
        );

        // 3. 嵌套 data.data[]
        let nested: Value = serde_json::from_str(
            r#"{"data":{"data":[{"id":"rhart-image-n-pro-official"},"jimeng-3.0"]}}"#,
        )
        .unwrap();
        assert_eq!(
            extract_model_ids_from_json(&nested),
            vec![
                "rhart-image-n-pro-official".to_string(),
                "jimeng-3.0".to_string()
            ]
        );

        // 4. Gemini models[]（自动去掉 models/ 前缀）
        let gemini: Value = serde_json::from_str(
            r#"{"models":[{"name":"models/gemini-2.5-flash-image-preview"},{"name":"imagen-3.0-generate-002"}]}"#,
        )
        .unwrap();
        assert_eq!(
            extract_model_ids_from_json(&gemini),
            vec![
                "gemini-2.5-flash-image-preview".to_string(),
                "imagen-3.0-generate-002".to_string()
            ]
        );

        // 5. 顶层数组与空数组
        let top_arr: Value = serde_json::from_str(r#"["flux-pro",{"model_name":"grok-2-image"}]"#).unwrap();
        assert_eq!(
            extract_model_ids_from_json(&top_arr),
            vec!["flux-pro".to_string(), "grok-2-image".to_string()]
        );
        let empty: Value = serde_json::from_str(r#"{"data":[]}"#).unwrap();
        assert!(extract_model_ids_from_json(&empty).is_empty());
    }

    #[test]
    fn test_runninghub_helpers() {
        assert_eq!(resolve_runninghub_v2_slug("nano-banana-pro"), ("rhart-image-n-pro-official", true));
        assert_eq!(resolve_runninghub_v2_slug("nano-banana-2"), ("rhart-image-n-g31-flash-official", false));
        assert_eq!(resolve_runninghub_v2_slug("flux-2-dev"), ("rhart-image/f-2-dev", true));
        assert_eq!(
            normalize_runninghub_origin("https://www.runninghub.cn/openapi/v2/"),
            "https://www.runninghub.cn"
        );
        assert_eq!(
            normalize_runninghub_origin("https://www.runninghub.cn/v1"),
            "https://www.runninghub.cn"
        );
        assert_eq!(
            normalize_runninghub_origin(""),
            "https://www.runninghub.cn"
        );
        assert_eq!(
            parse_runninghub_webapp_spec("1877265245566922753"),
            ("1877265245566922753".to_string(), "1".to_string(), "2".to_string())
        );
        assert_eq!(
            parse_runninghub_webapp_spec("1877265245566922753:3:9"),
            ("1877265245566922753".to_string(), "3".to_string(), "9".to_string())
        );
        assert_eq!(
            runninghub_image_url("https://www.runninghub.cn", "api/test.png"),
            "https://www.runninghub.cn/view?filename=api%2Ftest.png&type=input"
        );
        assert_eq!(
            runninghub_image_url("https://www.runninghub.cn", "https://cdn.example.com/a.png"),
            "https://cdn.example.com/a.png"
        );
        let v2_resp: Value = serde_json::from_str(
            r#"{"status":"SUCCESS","results":[{"url":"https://img.runninghub.cn/1.png"}]}"#,
        )
        .unwrap();
        assert_eq!(
            extract_runninghub_output_urls(&v2_resp),
            vec!["https://img.runninghub.cn/1.png".to_string()]
        );
    }

    #[test]
    fn test_aspect_size_alignment() {
        let s = compute_size_for_aspect("16:9", "1K").unwrap();
        let parts: Vec<u32> = s.split('x').map(|p| p.parse().unwrap()).collect();
        assert_eq!(parts[0] % 64, 0);
        assert_eq!(parts[1] % 64, 0);
        assert!(parts[0] > parts[1]);
    }

    #[test]
    fn test_pick_chat_model_prefers_chat_model() {
        let list: Vec<String> = [
            "wan2.6-t2i",
            "qwen-image-2.0",
            "MiniMax-M2.5",
            "deepseek-flash",
            "text-embedding-v4",
            "minimax-h3-image",
            "happywan",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(pick_chat_model_from_list(&list).as_deref(), Some("deepseek-flash"));
        assert!(pick_chat_model_from_list(&["qwen-image-2.0".to_string()]).is_none());
    }

    #[test]
    fn test_closest_aspect_ratio() {
        assert_eq!(closest_aspect_ratio(1000, 1000, GEMINI_ASPECT_RATIOS), "1:1");
        assert_eq!(closest_aspect_ratio(1920, 1080, GEMINI_ASPECT_RATIOS), "16:9");
        assert_eq!(closest_aspect_ratio(1080, 1920, GEMINI_ASPECT_RATIOS), "9:16");
        assert_eq!(closest_aspect_ratio(900, 600, GEMINI_ASPECT_RATIOS), "3:2");
        assert_eq!(closest_aspect_ratio(800, 600, GEMINI_ASPECT_RATIOS), "4:3");
        assert_eq!(closest_aspect_ratio(600, 900, GEMINI_ASPECT_RATIOS), "2:3");
        assert_eq!(closest_aspect_ratio(900, 600, IMAGEN_ASPECT_RATIOS), "4:3");
        assert_eq!(closest_aspect_ratio(0, 100, GEMINI_ASPECT_RATIOS), "1:1");
    }

    #[test]
    fn test_extract_chat_text_and_cleanup() {
        let v: Value = serde_json::from_str(
            r#"{"choices":[{"message":{"role":"assistant","content":"局部修改建议：「黑色指甲，其他细节保持不变。」"}}]}"#,
        )
        .unwrap();
        let s = extract_chat_text(&v).unwrap();
        assert_eq!(cleanup_polished(&s), "黑色指甲，其他细节保持不变。");
    }

    #[test]
    fn test_strip_url_query() {
        assert_eq!(
            strip_url_query("https://dashscope.oss.aliyuncs.com/a/b.png?Expires=123&Signature=abc"),
            "https://dashscope.oss.aliyuncs.com/a/b.png"
        );
        assert_eq!(
            strip_url_query("https://example.com/a.png"),
            "https://example.com/a.png"
        );
    }

    #[test]
    fn test_apply_lock_shape_constraint() {
        let zh = apply_lock_shape_constraint("仅将指甲改为淡黄色", true, true);
        assert!(zh.contains("严格保持原图轮廓"));
        // 已有约束不重复追加
        assert_eq!(apply_lock_shape_constraint(&zh, true, true), zh);
        // 英文自动追加英文约束
        let en = apply_lock_shape_constraint("Change nails to light yellow", true, true);
        assert!(en.contains("Strictly preserve"));
        // 文生图（无输入图）或关闭开关不追加
        assert_eq!(
            apply_lock_shape_constraint("一只橘猫", false, true),
            "一只橘猫"
        );
        assert_eq!(
            apply_lock_shape_constraint("仅将指甲改为淡黄色", true, false),
            "仅将指甲改为淡黄色"
        );
    }

    #[tokio::test]
    async fn test_sd_webui_mock_e2e() {
        use axum::{routing::{get, post}, Json, Router};

        // 构造一张 16x16 PNG 测试图
        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([64, 180, 120, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();
        let png_b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        let b64_for_i2i = png_b64.clone();
        let b64_for_t2i = png_b64.clone();

        let app = Router::new()
            .route(
                "/sdapi/v1/sd-models",
                get(|| async {
                    Json(json!([
                        { "title": "illustriousXL_v10.safetensors [abc123]", "model_name": "illustriousXL_v10" },
                        { "title": "majicMIX_realistic_v7.safetensors [def456]", "model_name": "majicMIX_realistic_v7" }
                    ]))
                }),
            )
            .route(
                "/sdapi/v1/loras",
                get(|| async {
                    Json(json!([
                        { "name": "add_detail", "alias": "add_detail" },
                        { "name": "coser_skin_v2", "alias": "coser_skin_v2" }
                    ]))
                }),
            )
            .route(
                "/sdapi/v1/samplers",
                get(|| async {
                    Json(json!([
                        { "name": "DPM++ 2M" },
                        { "name": "Euler a" }
                    ]))
                }),
            )
            .route(
                "/sdapi/v1/schedulers",
                get(|| async {
                    Json(json!([
                        { "name": "automatic", "label": "Automatic" },
                        { "name": "karras", "label": "Karras" }
                    ]))
                }),
            )
            .route(
                "/sdapi/v1/sd-vae",
                get(|| async {
                    Json(json!([
                        { "model_name": "sdxl_vae.safetensors" }
                    ]))
                }),
            )
            .route(
                "/sdapi/v1/upscalers",
                get(|| async {
                    Json(json!([
                        { "name": "Latent" },
                        { "name": "R-ESRGAN 4x+ Anime6B" }
                    ]))
                }),
            )
            .route(
                "/sdapi/v1/img2img",
                post(move |Json(body): Json<Value>| {
                    let b64 = b64_for_i2i.clone();
                    async move {
                        assert!(body.get("init_images").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0) == 1);
                        assert!((body["denoising_strength"].as_f64().unwrap() - 0.38).abs() < 1e-6);
                        assert_eq!(body["sampler_name"].as_str(), Some("DPM++ 2M"));
                        assert_eq!(body["scheduler"].as_str(), Some("Karras"));
                        assert_eq!(body["seed"].as_i64(), Some(42));
                        assert_eq!(body["resize_mode"].as_u64(), Some(1));
                        assert!(body["prompt"].as_str().unwrap().contains("<lora:coser_skin_v2:0.75>"));
                        assert_eq!(
                            body["override_settings"]["sd_model_checkpoint"].as_str(),
                            Some("illustriousXL_v10.safetensors [abc123]")
                        );
                        assert_eq!(
                            body["override_settings"]["CLIP_stop_at_last_layers"].as_u64(),
                            Some(2)
                        );
                        assert_eq!(
                            body["override_settings"]["sd_vae"].as_str(),
                            Some("sdxl_vae.safetensors")
                        );
                        Json(json!({ "images": [b64] }))
                    }
                }),
            )
            .route(
                "/sdapi/v1/txt2img",
                post(move |Json(body): Json<Value>| {
                    let b64 = b64_for_t2i.clone();
                    async move {
                        assert!(body.get("init_images").is_none());
                        assert_eq!(body["steps"].as_u64(), Some(20));
                        assert_eq!(body["enable_hr"].as_bool(), Some(true));
                        assert_eq!(body["hr_upscaler"].as_str(), Some("R-ESRGAN 4x+ Anime6B"));
                        Json(json!({ "images": [b64, b64] }))
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let profile = ProviderProfile {
            id: "profile-sd-webui".to_string(),
            name: "本地 SD WebUI / Forge".to_string(),
            protocol: ProviderProtocol::SdWebUi,
            preset_tag: "sdwebui".to_string(),
            base_url: format!("http://{}", addr),
            website_url: format!("http://{}", addr),
            api_key: String::new(),
            default_model: "illustriousXL_v10.safetensors [abc123]".to_string(),
            image_models: vec![],
            all_models: vec![],
            custom_models: vec!["my-custom-sd.safetensors".to_string()],
            enabled_image_models: vec![],
            enabled_text_models: vec![],
            auth_code: String::new(),
            polish_model: String::new(),
            supports_image: true,
            supports_text: false,
        };

        let http = Client::new();
        // 1. 拉取模型 + 本机资源（LoRA / 采样器 / 调度器 / VAE / 放大算法）
        let fetched = fetch_models(&http, &profile).await.unwrap();
        assert_eq!(fetched.total, 3);
        assert!(fetched.image_models.contains(&"illustriousXL_v10.safetensors [abc123]".to_string()));
        assert!(fetched.image_models.contains(&"my-custom-sd.safetensors".to_string()));

        let res = fetch_sd_webui_resources(&profile).await.unwrap();
        assert_eq!(res.loras.len(), 2);
        assert_eq!(res.samplers, vec!["DPM++ 2M", "Euler a"]);
        assert_eq!(res.schedulers, vec!["Automatic", "Karras"]);
        assert_eq!(res.vaes, vec!["sdxl_vae.safetensors"]);
        assert_eq!(res.upscalers, vec!["Latent", "R-ESRGAN 4x+ Anime6B"]);

        // 2. 图生图 img2img（含 LoRA 权重注入、采样器、调度器、种子、CLIP 跳过、VAE、缩放模式）
        let req_i2i = GenerateRequest {
            profile_id: profile.id.clone(),
            model: "illustriousXL_v10.safetensors [abc123]".to_string(),
            prompt: "clean stray wig hairs".to_string(),
            aspect_ratio: "auto".to_string(),
            size: "auto".to_string(),
            resolution_tier: "1K".to_string(),
            count: 1,
            auto_place: true,
            fit_mode: "selection".to_string(),
            denoising_strength: Some(0.38),
            negative_prompt: "blurry".to_string(),
            steps: Some(24),
            cfg_scale: Some(7.0),
            sd_loras: vec![SdLoraSelection {
                name: "coser_skin_v2".to_string(),
                weight: 0.75,
            }],
            sd_sampler: "DPM++ 2M".to_string(),
            sd_scheduler: "Karras".to_string(),
            sd_seed: Some(42),
            sd_clip_skip: Some(2),
            sd_vae: "sdxl_vae.safetensors".to_string(),
            sd_resize_mode: Some(1),
            ..Default::default()
        };
        let out_i2i = generate_images(
            &http,
            &profile,
            &req_i2i,
            vec![("canvas.png".to_string(), "image/png".to_string(), png_bytes)],
        )
        .await
        .unwrap();
        assert_eq!(out_i2i.len(), 1);
        assert_eq!(out_i2i[0].width, 16);

        // 3. 文生图 txt2img（2 张 + Hires.fix 高清修复）
        let mut req_t2i = req_i2i;
        req_t2i.count = 2;
        req_t2i.steps = Some(20);
        req_t2i.sd_hires_fix = true;
        req_t2i.sd_hires_scale = Some(1.5);
        req_t2i.sd_hires_upscaler = "R-ESRGAN 4x+ Anime6B".to_string();
        let out_t2i = generate_images(&http, &profile, &req_t2i, vec![]).await.unwrap();
        assert_eq!(out_t2i.len(), 2);

        server_handle.abort();
    }

    #[tokio::test]
    async fn test_provider_balance_mock_e2e() {
        use axum::{
            routing::{get, post},
            Json, Router,
        };

        let app = Router::new()
            .route(
                "/uc/openapi/accountStatus",
                post(|Json(body): Json<Value>| async move {
                    assert_eq!(body["apikey"].as_str(), Some("rh-key-123"));
                    Json(json!({
                        "code": 0,
                        "msg": "success",
                        "data": {
                            "remainCoins": "12450",
                            "remainMoney": "18.50",
                            "currency": "CNY",
                            "currentTaskCounts": "1",
                            "apiType": "NORMAL"
                        }
                    }))
                }),
            )
            .route(
                "/user/balance",
                get(|| async {
                    Json(json!({
                        "is_available": true,
                        "balance_infos": [{
                            "currency": "CNY",
                            "total_balance": "42.80",
                            "granted_balance": "10.00",
                            "topped_up_balance": "32.80"
                        }]
                    }))
                }),
            )
            .route(
                "/v1/user/info",
                get(|| async {
                    Json(json!({
                        "code": 20000,
                        "status": true,
                        "data": {
                            "balance": "5.00",
                            "chargeBalance": "50.00",
                            "totalBalance": "55.00"
                        }
                    }))
                }),
            )
            .route(
                "/v1/users/me/balance",
                get(|| async {
                    Json(json!({
                        "code": 0,
                        "status": true,
                        "data": {
                            "available_balance": 29.5,
                            "cash_balance": 20.0,
                            "voucher_balance": 9.5
                        }
                    }))
                }),
            )
            .route(
                "/v1/platform/balance",
                get(|| async {
                    Json(json!({
                        "object": "balance",
                        "is_available": true,
                        "balance_infos": [{
                            "currency": "CNY",
                            "cash_balance": "100.50",
                            "gift_balance": "20.00",
                            "frozen_balance": "0.00",
                            "credit_available": "0.00",
                            "total_available": "120.50"
                        }]
                    }))
                }),
            )
            .route(
                "/v1/platform/token_plan",
                get(|| async {
                    Json(json!({
                        "object": "token_plan",
                        "plan_code": "pro",
                        "period": { "start_at": "2026-11-01 00:00:00", "end_at": "2026-12-01 00:00:00" },
                        "quota": { "total_credits": 1000, "used_credits": 150, "remaining_credits": 850 }
                    }))
                }),
            )
            .route(
                "/v1/dashboard/billing/subscription",
                get(|| async { Json(json!({ "hard_limit_usd": 20.0 })) }),
            )
            .route(
                "/v1/dashboard/billing/usage",
                get(|| async { Json(json!({ "total_usage": 350.0 })) }),
            )
            .route(
                "/api/status",
                get(|| async {
                    Json(json!({
                        "success": true,
                        "data": { "usd_exchange_rate": 7, "price": 7 }
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{}", addr);
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let http = Client::builder().no_proxy().build().unwrap();
        let make_profile = |protocol: ProviderProtocol, tag: &str, api_key: &str| ProviderProfile {
            id: format!("p-{}", tag),
            name: tag.to_string(),
            protocol,
            preset_tag: tag.to_string(),
            base_url: base.clone(),
            website_url: String::new(),
            api_key: api_key.to_string(),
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
        };

        // 1. RunningHub
        let rh = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::RunningHub, "runninghub", "rh-key-123"),
        )
        .await
        .unwrap();
        assert!(rh.supported);
        assert_eq!(rh.summary, "12,450 RH币 · ¥18.50");
        assert!(rh.detail.contains("运行中任务 1"));

        // 2. DeepSeek
        let ds = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::OpenAiCompat, "deepseek", "sk-ds"),
        )
        .await
        .unwrap();
        assert!(ds.supported);
        assert_eq!(ds.summary, "¥42.80");

        // 3. SiliconFlow
        let sf = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::OpenAiCompat, "siliconflow", "sk-sf"),
        )
        .await
        .unwrap();
        assert!(sf.supported);
        assert_eq!(sf.summary, "¥55.00");

        // 4. Moonshot
        let ms = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::OpenAiCompat, "moonshot", "sk-ms"),
        )
        .await
        .unwrap();
        assert!(ms.supported);
        assert_eq!(ms.summary, "¥29.50");

        // 5. NewAPI / OneAPI relay (按 /api/status 汇率 1:7 自动折算人民币，明细保留原美元)
        let relay = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::OpenAiCompat, "custom", "sk-relay"),
        )
        .await
        .unwrap();
        assert!(relay.supported);
        assert_eq!(relay.summary, "¥115.50");
        assert!(relay.detail.contains("$16.50"));
        assert!(relay.detail.contains("汇率 1:7"));

        // 6. Local SD WebUI
        let sd = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::SdWebUi, "sdwebui", ""),
        )
        .await
        .unwrap();
        assert!(sd.supported);
        assert_eq!(sd.summary, "本地免费");

        // 7. 小米 MiMo (按量计费 + Token Plan)
        let mimo = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::OpenAiCompat, "mimo", "sk-mimo"),
        )
        .await
        .unwrap();
        assert!(mimo.supported);
        assert_eq!(mimo.summary, "¥120.50");
        assert!(mimo.detail.contains("现金 ¥100.50"));

        let mimo_tp = fetch_provider_balance(
            &http,
            &make_profile(ProviderProtocol::OpenAiCompat, "mimo", "tp-mimo"),
        )
        .await
        .unwrap();
        assert!(mimo_tp.supported);
        assert_eq!(mimo_tp.summary, "PRO 剩 85.0%");

        server_handle.abort();
    }

    #[tokio::test]
    async fn test_openai_compat_gemini_banana_passthrough_e2e() {
        use axum::{routing::post, Json, Router};

        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([250, 210, 40, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();
        let png_b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        let b64_resp = png_b64.clone();

        let app = Router::new().route(
            "/v1beta/models/gemini-nano-banana-pro:generateContent",
            post(move |Json(body): Json<Value>| {
                let b64 = b64_resp.clone();
                async move {
                    let parts = body["contents"][0]["parts"].as_array().unwrap();
                    assert_eq!(parts.len(), 2);
                    assert!(parts[1]["inlineData"]["data"].as_str().is_some());
                    assert_eq!(
                        body["generationConfig"]["imageConfig"]["imageSize"].as_str(),
                        Some("2K")
                    );
                    Json(json!({
                        "candidates": [{
                            "content": {
                                "parts": [{
                                    "inlineData": { "mimeType": "image/png", "data": b64 }
                                }]
                            }
                        }]
                    }))
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let profile = ProviderProfile {
            id: "profile-tokeness".to_string(),
            name: "Tokeness".to_string(),
            protocol: ProviderProtocol::OpenAiCompat,
            preset_tag: "custom".to_string(),
            base_url: format!("http://{}/v1", addr),
            website_url: "https://tokeness.ai".to_string(),
            api_key: "sk-test".to_string(),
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
        };
        let req = GenerateRequest {
            profile_id: profile.id.clone(),
            model: "gemini-nano-banana-pro".to_string(),
            prompt: "recolor nails to pastel yellow".to_string(),
            aspect_ratio: "auto".to_string(),
            size: "auto".to_string(),
            resolution_tier: "2K".to_string(),
            count: 1,
            capture_id: None,
            capture_bounds: None,
            reference_images: vec![],
            source_name: None,
            capture_doc_id: None,
            slots: vec![],
            auto_place: true,
            fit_mode: "selection".to_string(),
            lock_shape: false,
            denoising_strength: None,
            negative_prompt: String::new(),
            steps: None,
            cfg_scale: None,
            ..Default::default()
        };

        let http = Client::builder().no_proxy().build().unwrap();
        let imgs = generate_images(
            &http,
            &profile,
            &req,
            vec![("canvas.png".to_string(), "image/png".to_string(), png_bytes)],
        )
        .await
        .unwrap();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].width, 16);

        server_handle.abort();
    }

    #[test]
    fn test_resolve_openai_size_and_quality() {
        use crate::models::SelectionBounds;
        let base_req = GenerateRequest {
            profile_id: "p".to_string(),
            model: "seedream-v4".to_string(),
            prompt: "test".to_string(),
            aspect_ratio: "auto".to_string(),
            size: "auto".to_string(),
            resolution_tier: "2K".to_string(),
            count: 1,
            capture_id: None,
            capture_bounds: Some(SelectionBounds {
                left: 0,
                top: 0,
                right: 1600,
                bottom: 900,
                width: 1600,
                height: 900,
            }),
            reference_images: vec![],
            source_name: None,
            capture_doc_id: None,
            slots: vec![],
            auto_place: true,
            fit_mode: "selection".to_string(),
            lock_shape: false,
            denoising_strength: None,
            negative_prompt: String::new(),
            steps: None,
            cfg_scale: None,
            ..Default::default()
        };

        // 1. 通用模型在 auto 比例 + 2K 下按选区真实宽高比生成 2K 尺寸（1600x900 → 2048x1152）
        let (sz, q) = resolve_openai_size_and_quality("seedream-v4", "https://tokeness.ai/v1", &base_req);
        assert_eq!(sz.as_deref(), Some("2048x1152"));
        assert_eq!(q, None);

        // 2. 中转 gpt-image-2.6 在 2K 下放行真实 2K 尺寸 + quality=high（不再被误锁 1K）
        let (gpt2_sz, gpt2_q) =
            resolve_openai_size_and_quality("gpt-image-2.6", "https://tokeness.ai/v1", &base_req);
        assert_eq!(gpt2_sz.as_deref(), Some("2048x1152"));
        assert_eq!(gpt2_q, Some("high"));

        // 3. 官方 gpt-image-1 约束在 OpenAI 合法尺寸表 + quality
        let (gpt1_sz, gpt1_q) =
            resolve_openai_size_and_quality("gpt-image-1", "https://api.openai.com/v1", &base_req);
        assert_eq!(gpt1_sz.as_deref(), Some("1536x1024"));
        assert_eq!(gpt1_q, Some("high"));

        let mut req_1k = base_req;
        req_1k.resolution_tier = "1K".to_string();
        let (_, gpt_q_1k) =
            resolve_openai_size_and_quality("gpt-image-1", "https://api.openai.com/v1", &req_1k);
        assert_eq!(gpt_q_1k, Some("medium"));
    }

    #[tokio::test]
    async fn test_relay_balance_distinguishes_transient_error_from_unsupported() {
        use axum::{http::StatusCode, routing::get, Router};

        // 1. 429 限流应返回 Err（可重试），绝不能误判为 supported=false
        let app_429 = Router::new()
            .route(
                "/v1/dashboard/billing/subscription",
                get(|| async { StatusCode::TOO_MANY_REQUESTS }),
            )
            .route(
                "/dashboard/billing/credit_grants",
                get(|| async { StatusCode::NOT_FOUND }),
            );
        let l1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr1 = l1.local_addr().unwrap();
        let h1 = tokio::spawn(async move {
            let _ = axum::serve(l1, app_429).await;
        });

        let http = Client::builder().no_proxy().build().unwrap();
        let mut prof = ProviderProfile {
            id: "p1".to_string(),
            name: "Tokeness".to_string(),
            protocol: ProviderProtocol::OpenAiCompat,
            preset_tag: "custom".to_string(),
            base_url: format!("http://{}/v1", addr1),
            website_url: String::new(),
            api_key: "sk-test".to_string(),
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
        };
        let err = fetch_provider_balance(&http, &prof).await;
        assert!(err.is_err(), "429 must return Err, not supported=false");
        h1.abort();

        // 2. 两个端点均明确返回 404 时才判定 supported=false
        let app_404 = Router::new()
            .route(
                "/v1/dashboard/billing/subscription",
                get(|| async { StatusCode::NOT_FOUND }),
            )
            .route(
                "/dashboard/billing/credit_grants",
                get(|| async { StatusCode::NOT_FOUND }),
            );
        let l2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = l2.local_addr().unwrap();
        let h2 = tokio::spawn(async move {
            let _ = axum::serve(l2, app_404).await;
        });
        prof.base_url = format!("http://{}/v1", addr2);
        let res = fetch_provider_balance(&http, &prof).await.unwrap();
        assert!(!res.supported);
        h2.abort();
    }
}
