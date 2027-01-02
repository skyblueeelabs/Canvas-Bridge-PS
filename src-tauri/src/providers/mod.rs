use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::ImageEncoder;
use reqwest::Client;
use serde_json::Value;

use crate::models::{
    FetchModelsResult, GenerateRequest, ProviderProfile, ProviderProtocol,
    RUNNINGHUB_DEFAULT_MODELS,
};

const TIMEOUT_MODELS: Duration = Duration::from_secs(35);
const TIMEOUT_POLISH: Duration = Duration::from_secs(45);
const TIMEOUT_IMAGE_GEN: Duration = Duration::from_secs(240);

mod balance;
pub mod comfyui;
mod gemini;
mod openai;
mod polish;
mod runninghub;
mod sd_webui;
#[cfg(test)]
mod tests;

pub use balance::fetch_provider_balance;
pub use comfyui::{
    builtin_comfy_workflow_templates, extract_prompt_json_from_png, fetch_comfy_catalog,
    generate_comfyui, inspect_workflow_json, interrupt_comfyui_run,
};
pub use polish::{apply_lock_shape_constraint, polish_prompt};
pub use sd_webui::fetch_sd_webui_resources;

use gemini::generate_gemini;
use openai::generate_openai_compat;
use runninghub::generate_runninghub;
use sd_webui::{fetch_sd_webui_models, generate_sd_webui};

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

async fn send_models_once(
    client: &Client,
    url: &str,
    api_key: &str,
) -> Result<reqwest::Response, reqwest::Error> {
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
        ProviderProtocol::RunningHub | ProviderProtocol::SdWebUi | ProviderProtocol::ComfyUi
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
            let is_tokeness_ai =
                host_lower == "tokeness.ai" || host_lower.ends_with(".tokeness.ai");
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
                .map_err(|e| {
                    anyhow!(
                        "请求 Gemini 模型列表失败: {}",
                        describe_reqwest_error(&e, Some(&url))
                    )
                })?;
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
        ProviderProtocol::ComfyUi => {
            // 仅验证 ComfyUI 连通性；工作流列表由调用方从本地工作流库合并返回
            comfyui::fetch_comfyui_status(client, profile).await?;
        }
    }

    // 始终合并用户手动添加的模型，刷新模型列表时永不丢失
    for m in &profile.custom_models {
        push_unique_model(&mut all_models, m.clone());
    }

    all_models.sort();
    let image_models: Vec<String> = if matches!(
        effective_protocol,
        ProviderProtocol::RunningHub | ProviderProtocol::SdWebUi | ProviderProtocol::ComfyUi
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
    mask_png: Option<&[u8]>,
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
    if !matches!(
        effective_protocol,
        ProviderProtocol::SdWebUi | ProviderProtocol::ComfyUi
    ) && profile.api_key.trim().is_empty()
    {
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
                generate_sd_webui(profile, &model, req, input_images, mask_png).await
            }
            ProviderProtocol::ComfyUi => {
                return Err(anyhow!("ComfyUI 请通过工作流执行入口调用"));
            }
        };
        match result {
            Ok(images) => return Ok(images),
            Err(e) => {
                let msg = e.to_string();
                let transient = [
                    "HTTP 429", "HTTP 500", "HTTP 502", "HTTP 503", "HTTP 504", "HTTP 509",
                ]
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
        "16:9" => Some((
            (base as f64 * 1.333).round() as u32,
            (base as f64 * 0.75).round() as u32,
        )),
        "9:16" => Some((
            (base as f64 * 0.75).round() as u32,
            (base as f64 * 1.333).round() as u32,
        )),
        "4:3" => Some((
            (base as f64 * 1.155).round() as u32,
            (base as f64 * 0.866).round() as u32,
        )),
        "3:4" => Some((
            (base as f64 * 0.866).round() as u32,
            (base as f64 * 1.155).round() as u32,
        )),
        "3:2" => Some((
            (base as f64 * 1.225).round() as u32,
            (base as f64 * 0.816).round() as u32,
        )),
        "2:3" => Some((
            (base as f64 * 0.816).round() as u32,
            (base as f64 * 1.225).round() as u32,
        )),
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
                    if status.as_u16() >= 400
                        && status.as_u16() < 500
                        && status.as_u16() != 408
                        && status.as_u16() != 429
                    {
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
            let next_mode = if attempt == 1 {
                "直连兜底"
            } else {
                "常规重试"
            };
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
    encoder.write_image(
        rgba.as_raw(),
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )?;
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
