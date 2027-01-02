use anyhow::{anyhow, Result};
use reqwest::multipart::{Form, Part};
use reqwest::Client;
use serde_json::{json, Value};

use crate::models::{GenerateRequest, ProviderProfile};

use super::gemini::generate_gemini;
use super::{
    compute_size_for_aspect, decode_base64_image, download_image_bytes, normalize_to_png_async,
    openai_v1_url, parse_api_response, to_data_url, truncate, ApiFailure, DecodedImage,
    TIMEOUT_IMAGE_GEN,
};

pub(super) fn is_gemini_native_image_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("gemini") || lower.contains("nano-banana") || lower.contains("banana")
}

pub(super) fn is_strict_openai_gpt_image_1(model: &str, base_url: &str) -> bool {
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

pub(super) fn is_gpt_image_family(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("gpt-image") || lower.starts_with("gpt-4o-image")
}

pub(super) fn resolve_openai_size_and_quality(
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
        if let Some(b) = req
            .capture_bounds
            .as_ref()
            .filter(|b| b.width > 0 && b.height > 0)
        {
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

pub(super) fn is_size_or_quality_rejected(err: &ApiFailure) -> bool {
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

pub(super) async fn generate_openai_compat(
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

pub(super) struct OpenAiEditCtx<'a> {
    url: &'a str,
    profile: &'a ProviderProfile,
    model: &'a str,
    prompt: &'a str,
    input_images: &'a [(String, String, Vec<u8>)],
    count: u8,
    size: Option<&'a str>,
    quality: Option<&'a str>,
}

pub(super) async fn generate_openai_text2image(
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

pub(super) async fn edit_openai_multipart(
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

pub(super) async fn edit_openai_json(
    client: &Client,
    ctx: &OpenAiEditCtx<'_>,
) -> Result<Value, ApiFailure> {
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
