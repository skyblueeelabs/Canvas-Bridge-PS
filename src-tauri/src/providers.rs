use std::io::Cursor;

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use image::ImageFormat;
use reqwest::multipart::{Form, Part};
use reqwest::Client;
use serde_json::{json, Value};

use crate::models::{FetchModelsResult, GenerateRequest, ProviderProfile, ProviderProtocol};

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
    if base.ends_with("/v1") {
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
    if profile.base_url.trim().is_empty() {
        return Err(anyhow!("请先在渠道设置中填写 Base URL"));
    }
    if profile.api_key.trim().is_empty() {
        return Err(anyhow!("请先在渠道设置中填写 API Key"));
    }
    let model = if !req.model.trim().is_empty() {
        req.model.trim().to_string()
    } else {
        profile.default_model.trim().to_string()
    };
    if model.is_empty() {
        return Err(anyhow!("请先选择一个生图模型"));
    }

    match profile.protocol {
        ProviderProtocol::OpenAiCompat => {
            generate_openai_compat(client, profile, &model, req, input_images).await
        }
        ProviderProtocol::Gemini => {
            generate_gemini(client, profile, &model, req, input_images).await
        }
    }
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

async fn generate_openai_compat(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: Vec<(String, String, Vec<u8>)>,
) -> Result<Vec<DecodedImage>> {
    let count = req.count.clamp(1, 4);
    let explicit_size = if !req.size.trim().is_empty() && req.size != "auto" {
        Some(req.size.trim().to_string())
    } else if !req.aspect_ratio.trim().is_empty() && req.aspect_ratio != "auto" {
        compute_size_for_aspect(req.aspect_ratio.trim(), req.resolution_tier.trim())
    } else {
        None
    };

    let response_json: Value = if !input_images.is_empty() {
        // Image-to-Image / Edit via standard OpenAI multipart /v1/images/edits
        let url = openai_v1_url(&profile.base_url, "images/edits");
        let mut form = Form::new()
            .text("model", model.to_string())
            .text("prompt", req.prompt.clone())
            .text("n", count.to_string());

        if let Some(ref sz) = explicit_size {
            form = form.text("size", sz.clone());
        }
        let field_name = if input_images.len() > 1 { "image[]" } else { "image" };
        for (fname, mime, bytes) in input_images {
            let part = Part::bytes(bytes)
                .file_name(fname)
                .mime_str(&mime)
                .unwrap_or_else(|_| Part::bytes(vec![]));
            form = form.part(field_name.to_string(), part);
        }

        let resp = client
            .post(&url)
            .bearer_auth(profile.api_key.trim())
            .multipart(form)
            .send()
            .await
            .with_context(|| format!("调用图生图接口失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "生图失败 (HTTP {}): {}",
                status.as_u16(),
                extract_error_message(&text)
            ));
        }
        serde_json::from_str(&text)
            .with_context(|| format!("接口返回非 JSON: {}", truncate(&text, 220)))?
    } else {
        // Text-to-Image via standard OpenAI JSON /v1/images/generations
        let url = openai_v1_url(&profile.base_url, "images/generations");
        let mut payload = json!({
            "model": model,
            "prompt": req.prompt,
            "n": count,
        });
        if let Some(obj) = payload.as_object_mut() {
            if let Some(ref sz) = explicit_size {
                // Only send size, never combine size + aspect_ratio
                obj.insert("size".to_string(), Value::String(sz.clone()));
            }
            if !model.to_ascii_lowercase().starts_with("gpt-image") {
                obj.insert("response_format".to_string(), Value::String("b64_json".to_string()));
            }
        }

        let resp = client
            .post(&url)
            .bearer_auth(profile.api_key.trim())
            .json(&payload)
            .send()
            .await
            .with_context(|| format!("调用文生图接口失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "生图失败 (HTTP {}): {}",
                status.as_u16(),
                extract_error_message(&text)
            ));
        }
        serde_json::from_str(&text)
            .with_context(|| format!("接口返回非 JSON: {}", truncate(&text, 220)))?
    };

    let mut out = Vec::new();
    if let Some(arr) = response_json.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(b64) = item.get("b64_json").and_then(|v| v.as_str()) {
                let raw = decode_base64_image(b64)?;
                out.push(normalize_to_png(&raw)?);
            } else if let Some(img_url) = item.get("url").and_then(|v| v.as_str()) {
                let dl = client.get(img_url).send().await?.bytes().await?;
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

async fn generate_gemini(
    client: &Client,
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: Vec<(String, String, Vec<u8>)>,
) -> Result<Vec<DecodedImage>> {
    let base = normalize_base(&profile.base_url);
    let prefix = if base.ends_with("/v1beta") {
        base
    } else {
        format!("{}/v1beta", base)
    };
    let clean_model = model.trim_start_matches("models/");

    // Imagen models use :predict; Gemini native image models use :generateContent
    if clean_model.to_ascii_lowercase().starts_with("imagen") {
        let url = format!("{}/models/{}:predict", prefix, clean_model);
        let mut params = json!({
            "sampleCount": req.count.clamp(1, 4)
        });
        if !req.aspect_ratio.is_empty() && req.aspect_ratio != "auto" {
            params["aspectRatio"] = Value::String(req.aspect_ratio.clone());
        }
        let body = json!({
            "instances": [{ "prompt": req.prompt }],
            "parameters": params
        });
        let resp = client
            .post(&url)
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
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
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
    if !req.aspect_ratio.is_empty() && req.aspect_ratio != "auto" {
        img_cfg.insert("aspectRatio".to_string(), Value::String(req.aspect_ratio.clone()));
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

    let resp = client
        .post(&url)
        .header("x-goog-api-key", profile.api_key.trim())
        .bearer_auth(profile.api_key.trim())
        .json(&body)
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
                    if let Some(data) = inline.and_then(|i| i.get("data")).and_then(|d| d.as_str()) {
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
}
