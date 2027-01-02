use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde_json::{json, Value};

use crate::models::{ProviderProfile, ProviderProtocol};

use super::{extract_error_message, normalize_base, openai_v1_url, truncate, TIMEOUT_POLISH};

pub(super) fn pick_chat_model_from_list(all_models: &[String]) -> Option<String> {
    let excluded = [
        "embedding",
        "whisper",
        "tts",
        "audio",
        "asr",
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
        "happyhorse",
        "videoedit",
        "decision",
        "lingdt",
        "agentar",
        "image",
        "imagen",
        "dall-e",
        "dalle",
        "flux",
        "seedream",
        "seededit",
        "sdxl",
        "sd3",
        "stable-diffusion",
        "wan",
        "kolors",
        "ideogram",
        "midjourney",
        "recraft",
        "hidream",
        "kontext",
        "bagel",
        "banana",
        "cogview",
        "hunyuan",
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
        "deepseek",
        "glm",
        "kimi",
        "gpt-4",
        "gpt-5",
        "qwen3",
        "qwen4",
        "minimax-m",
        "flash",
        "plus",
        "pro",
    ];
    for p in preferred {
        if let Some(m) = candidates
            .iter()
            .find(|m| m.to_ascii_lowercase().contains(p))
        {
            return Some((*m).clone());
        }
    }
    candidates.first().map(|m| (*m).to_string())
}

pub(super) fn pick_chat_model(profile: &ProviderProfile) -> Option<String> {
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

pub(super) fn content_text(v: Option<&Value>) -> Option<String> {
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

pub(super) fn extract_chat_text(v: &Value) -> Option<String> {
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

pub(super) fn extract_gemini_text(v: &Value) -> Option<String> {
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

pub(super) fn cleanup_polished(raw: &str) -> String {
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
        matches!(c, '"' | '\'' | '`' | '“' | '”' | '「' | '」' | '《' | '》')
    });
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 图生图 / 局部修图锁形保边约束：仅附加到发送给上游模型的提示词，避免重复拼接
pub fn apply_lock_shape_constraint(
    prompt: &str,
    has_input_image: bool,
    lock_shape: bool,
) -> String {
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
        pick_chat_model(profile)
            .ok_or_else(|| anyhow!("当前供应商未指定 AI 润饰模型，请先在提示词输入框左下角选择"))?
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
        ProviderProtocol::RunningHub | ProviderProtocol::SdWebUi | ProviderProtocol::ComfyUi => {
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
