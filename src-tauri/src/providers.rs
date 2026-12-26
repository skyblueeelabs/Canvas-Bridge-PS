use std::io::Cursor;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use image::ImageFormat;
use reqwest::multipart::{Form, Part};
use reqwest::Client;
use serde_json::{json, Value};
use tokio::task::JoinSet;

use crate::models::{FetchModelsResult, GenerateRequest, ProviderProfile, ProviderProtocol};

const TIMEOUT_MODELS: Duration = Duration::from_secs(35);
const TIMEOUT_POLISH: Duration = Duration::from_secs(45);
const TIMEOUT_IMAGE_GEN: Duration = Duration::from_secs(240);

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
    ];
    included.iter().any(|k| lower.contains(k))
}

pub async fn fetch_models(client: &Client, profile: &ProviderProfile) -> Result<FetchModelsResult> {
    if profile.base_url.trim().is_empty() {
        return Err(anyhow!("请先填写 API Base URL"));
    }
    if profile.api_key.trim().is_empty() {
        return Err(anyhow!("请先填写 API Key"));
    }

    let mut all_models: Vec<String> = Vec::new();

    match profile.protocol {
        ProviderProtocol::OpenAiCompat => {
            let mut url = openai_v1_url(&profile.base_url, "models");
            let lower = url.to_ascii_lowercase();
            if !lower.contains("openai.com") && !lower.contains("googleapis.com") {
                url.push_str(if url.contains('?') { "&limit=100" } else { "?limit=100" });
            }
            let resp = client
                .get(&url)
                .timeout(TIMEOUT_MODELS)
                .bearer_auth(profile.api_key.trim())
                .send()
                .await
                .with_context(|| format!("请求模型列表失败: {}", url))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(anyhow!("拉取模型失败 (HTTP {}): {}", status.as_u16(), truncate(&text, 240)));
            }
            let json: Value = serde_json::from_str(&text)
                .with_context(|| format!("模型列表响应不是合法 JSON: {}", truncate(&text, 180)))?;
            if let Some(arr) = json.get("data").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                        let s = id.trim();
                        if !s.is_empty() && !all_models.iter().any(|x| x == s) {
                            all_models.push(s.to_string());
                        }
                    }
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
                .with_context(|| format!("请求 Gemini 模型列表失败: {}", url))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(anyhow!("拉取 Gemini 模型失败 (HTTP {}): {}", status.as_u16(), truncate(&text, 240)));
            }
            let json: Value = serde_json::from_str(&text)?;
            if let Some(arr) = json.get("models").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                        let short = name.trim().trim_start_matches("models/");
                        if !short.is_empty() && !all_models.iter().any(|x| x == short) {
                            all_models.push(short.to_string());
                        }
                    }
                }
            }
        }
    }

    all_models.sort();
    let image_models: Vec<String> = all_models
        .iter()
        .filter(|m| is_likely_image_model(m))
        .cloned()
        .collect();
    let total = all_models.len();
    Ok(FetchModelsResult {
        image_models,
        all_models,
        total,
    })
}

pub async fn generate_images(
    client: &Client,
    profile: &ProviderProfile,
    req: &GenerateRequest,
    input_images: Vec<(String, String, Vec<u8>)>, // (filename, mime, bytes)
) -> Result<Vec<DecodedImage>> {
    let input_images = input_images.as_slice();
    if profile.base_url.trim().is_empty() {
        return Err(anyhow!("请先在供应商设置中填写 Base URL"));
    }
    if profile.api_key.trim().is_empty() {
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
    if model.is_empty() {
        return Err(anyhow!("请先选择一个生图模型"));
    }

    // 上游偶发繁忙（429 / 5xx 尤其 509 resource_busy）自动重试一次
    let mut last_err: Option<anyhow::Error> = None;
    for attempt in 0..2u32 {
        let result = match profile.protocol.clone() {
            ProviderProtocol::OpenAiCompat => {
                generate_openai_compat(client, profile, &model, req, input_images).await
            }
            ProviderProtocol::Gemini => {
                generate_gemini(client, profile, &model, req, input_images).await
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
            match Client::builder()
                .no_proxy()
                .timeout(TIMEOUT_IMAGE_GEN)
                .build()
            {
                Ok(direct_client) => direct_client.get(img_url).send().await,
                Err(e) => {
                    last_err = format!("构建直连客户端失败: {}", e);
                    break;
                }
            }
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

async fn generate_openai_compat(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: &[(String, String, Vec<u8>)],
) -> Result<Vec<DecodedImage>> {
    let count = req.count.clamp(1, 4);
    let explicit_size = if !req.size.trim().is_empty() && req.size != "auto" {
        Some(req.size.trim().to_string())
    } else if !req.aspect_ratio.trim().is_empty() && req.aspect_ratio != "auto" {
        compute_size_for_aspect(req.aspect_ratio.trim(), req.resolution_tier.trim())
    } else {
        None
    };
    let size = explicit_size.as_deref();

    let response_json: Value = if input_images.is_empty() {
        // Text-to-Image via standard OpenAI JSON /v1/images/generations
        generate_openai_text2image(client, profile, model, req, count, size)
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
        };
        match edit_openai_multipart(client, &edit_ctx).await {
            Ok(v) => v,
            Err(first) if first.is_encoding_mismatch() => {
                // 部分中转（如蚂蚁 MaaS）无法转换 multipart，改为 JSON + data URL 提交
                match edit_openai_json(client, &edit_ctx).await {
                    Ok(v) => v,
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
                out.push(normalize_to_png(&raw)?);
            } else if let Some(img_url) = item.get("url").and_then(|v| v.as_str()) {
                let dl = download_image_bytes(client, img_url).await?;
                out.push(normalize_to_png(&dl)?);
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
}

async fn generate_openai_text2image(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    count: u8,
    size: Option<&str>,
) -> Result<Value, ApiFailure> {
    let url = openai_v1_url(&profile.base_url, "images/generations");
    let send_b64_param = !model.to_ascii_lowercase().starts_with("gpt-image");
    let build_payload = |with_response_format: bool| {
        let mut payload = json!({
            "model": model,
            "prompt": req.prompt,
            "n": count,
        });
        if let Some(obj) = payload.as_object_mut() {
            if let Some(sz) = size {
                // Only send size, never combine size + aspect_ratio
                obj.insert("size".to_string(), Value::String(sz.to_string()));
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
        .json(&build_payload(send_b64_param))
        .send()
        .await;
    match parse_api_response(resp, "文生图接口").await {
        Ok(v) => Ok(v),
        Err(first) if send_b64_param && matches!(first.status, Some(400) | Some(422)) => {
            // 部分国产厂商/中转不支持 response_format=b64_json，自动去掉该字段重试一次
            let retry = client
                .post(&url)
                .timeout(TIMEOUT_IMAGE_GEN)
                .bearer_auth(profile.api_key.trim())
                .json(&build_payload(false))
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
                    out.push(normalize_to_png(&raw)?);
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
                        out.push(normalize_to_png(&raw)?);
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
    };

    let cleaned = cleanup_polished(&raw);
    if cleaned.is_empty() {
        return Err(anyhow!("AI 润饰返回为空"));
    }
    Ok(cleaned)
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

fn normalize_to_png(raw: &[u8]) -> Result<DecodedImage> {
    let img = image::load_from_memory(raw).context("无法解析返回的图片字节流")?;
    let width = img.width();
    let height = img.height();
    let mut png_bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)?;
    Ok(DecodedImage {
        png_bytes,
        width,
        height,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
