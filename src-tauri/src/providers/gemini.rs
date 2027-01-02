use anyhow::{anyhow, Result};
use base64::Engine;
use reqwest::Client;
use serde_json::{json, Value};
use tokio::task::JoinSet;

use crate::models::{GenerateRequest, ProviderProfile};

use super::{
    decode_base64_image, extract_error_message, normalize_base, normalize_to_png_async, truncate,
    DecodedImage, TIMEOUT_IMAGE_GEN,
};

pub(super) const GEMINI_ASPECT_RATIOS: &[(&str, f64)] = &[
    ("1:1", 1.0),
    ("4:3", 4.0 / 3.0),
    ("3:4", 3.0 / 4.0),
    ("3:2", 3.0 / 2.0),
    ("2:3", 2.0 / 3.0),
    ("16:9", 16.0 / 9.0),
    ("9:16", 9.0 / 16.0),
];

pub(super) const IMAGEN_ASPECT_RATIOS: &[(&str, f64)] = &[
    ("1:1", 1.0),
    ("4:3", 4.0 / 3.0),
    ("3:4", 3.0 / 4.0),
    ("16:9", 16.0 / 9.0),
    ("9:16", 9.0 / 16.0),
];

/// 按对数宽高比距离选出最贴近选区/捕获尺寸的标准比例，避免模型默认输出 1:1 导致局部重绘构图偏移
pub(super) fn closest_aspect_ratio(
    width: i32,
    height: i32,
    candidates: &[(&'static str, f64)],
) -> &'static str {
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

pub(super) async fn generate_gemini(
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
    let explicit_aspect = (!req.aspect_ratio.trim().is_empty()
        && req.aspect_ratio.trim() != "auto")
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
        img_cfg.insert(
            "imageSize".to_string(),
            Value::String(req.resolution_tier.clone()),
        );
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

pub(super) async fn call_gemini_generate_once(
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
