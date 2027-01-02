use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use chrono::Utc;
use reqwest::Client;
use serde_json::{json, Value};

use crate::models::{
    GenerateRequest, ProviderBalance, ProviderProfile, SdLoraItem, SdLoraSelection,
    SdWebUiResources,
};
use crate::storage::AppStorage;

use super::{
    compute_size_for_aspect, decode_base64_image, describe_reqwest_error, extract_error_message,
    normalize_base, normalize_to_png_async, push_unique_model, truncate, DecodedImage,
    TIMEOUT_IMAGE_GEN,
};

pub(super) fn build_sd_webui_client(timeout: Duration) -> Result<Client> {
    // 本地/局域网 SD WebUI 强制直连 no_proxy，避免系统代理/Clash 劫持 127.0.0.1:7860
    Client::builder()
        .no_proxy()
        .timeout(timeout)
        .build()
        .context("构建本地 SD WebUI 直连客户端失败")
}

pub(super) fn attach_sd_webui_auth(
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

pub(super) fn normalize_sd_webui_base(raw: &str) -> String {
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

pub(super) async fn fetch_sd_webui_models(profile: &ProviderProfile) -> Result<Vec<String>> {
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

/// 从 `/sdapi/v1/memory` 解析显存/内存用量与设备标签。
/// 兼容标准 A1111/Forge 的嵌套结构 `{"ram": {...}, "cuda": {"system": {"free", "used", "total"}}}`
/// 以及扁平设备键结构 `{"cuda:0": {"free", "used", "total"}}` / `xpu:0` / `mps`，纯 CPU 回退至 `ram`。
pub(super) fn parse_sd_memory_info(memory: &Value) -> Option<(String, String)> {
    let map = memory.as_object()?;
    let gb = 1024.0 * 1024.0 * 1024.0;

    let read_usage = |obj: &Value| -> Option<(f64, f64)> {
        let total = obj.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if total <= 0.0 {
            return None;
        }
        let free = obj.get("free").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let used = obj
            .get("used")
            .and_then(|v| v.as_f64())
            .unwrap_or((total - free).max(0.0));
        Some((used.max(0.0), total))
    };

    let format_device_name = |key: &str| -> String {
        if key == "cuda" || key == "cuda:0" {
            "CUDA".to_string()
        } else if let Some(idx) = key.strip_prefix("cuda:") {
            format!("CUDA {}", idx)
        } else {
            key.to_uppercase()
        }
    };

    // 1. 标准 A1111 / Forge：cuda.system.{free,used,total} 或扁平 cuda.{free,used,total}
    if let Some(cuda) = map.get("cuda") {
        if let Some((used, total)) = cuda
            .get("system")
            .and_then(read_usage)
            .or_else(|| read_usage(cuda))
        {
            return Some((
                format!("显存 {:.1}/{:.1}GB", used / gb, total / gb),
                "CUDA".to_string(),
            ));
        }
    }

    // 2. 扁平 GPU 设备键（cuda:0 / xpu:0 / mps 等）
    let preferred_gpu = map.iter().find_map(|(k, v)| {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("cuda:") || lower.starts_with("xpu") || lower == "mps" {
            let (used, total) = v
                .get("system")
                .and_then(read_usage)
                .or_else(|| read_usage(v))?;
            Some((k.as_str(), used, total))
        } else {
            None
        }
    });
    if let Some((key, used, total)) = preferred_gpu {
        return Some((
            format!("显存 {:.1}/{:.1}GB", used / gb, total / gb),
            format_device_name(key),
        ));
    }

    // 3. 其他非 ram 设备
    let other_dev = map.iter().find_map(|(k, v)| {
        if k.eq_ignore_ascii_case("ram") {
            return None;
        }
        let (used, total) = v
            .get("system")
            .and_then(read_usage)
            .or_else(|| read_usage(v))?;
        Some((k.as_str(), used, total))
    });
    if let Some((key, used, total)) = other_dev {
        return Some((
            format!("显存 {:.1}/{:.1}GB", used / gb, total / gb),
            format_device_name(key),
        ));
    }

    // 4. 纯 CPU 部署回退到系统内存并如实标注
    if let Some((used, total)) = map.get("ram").and_then(read_usage) {
        return Some((
            format!("内存 {:.1}/{:.1}GB", used / gb, total / gb),
            "CPU（未检测到独显显存）".to_string(),
        ));
    }

    None
}

/// 探测本地 SD WebUI / Forge 连通性，并汇总当前模型、显存与队列状态（服务于顶部状态胶囊与供应商页）
pub async fn fetch_sd_webui_status(profile: &ProviderProfile) -> Result<ProviderBalance> {
    let base = normalize_sd_webui_base(&profile.base_url);
    let client = build_sd_webui_client(Duration::from_secs(10))?;
    let api_key = profile.api_key.clone();
    let checked_at = Utc::now().to_rfc3339();

    let fetch = |path: &'static str| {
        let client = client.clone();
        let url = format!("{}{}", base, path);
        let key = api_key.clone();
        async move {
            let resp = attach_sd_webui_auth(client.get(&url), &key).send().await;
            match resp {
                Ok(r) if r.status().is_success() => r
                    .json::<Value>()
                    .await
                    .map_err(|e| format!("{} 返回非 JSON: {}", path, e)),
                Ok(r) => Err(format!("{} 返回 HTTP {}", path, r.status().as_u16())),
                Err(e) => Err(describe_reqwest_error(&e, Some(&url))),
            }
        }
    };

    let (options_r, memory_r, queue_r, progress_r) = tokio::join!(
        fetch("/sdapi/v1/options"),
        fetch("/sdapi/v1/memory"),
        fetch("/sdapi/v1/queue-status"),
        fetch("/sdapi/v1/progress?skip_current_image=true")
    );

    // /options 作为可达性探针：失败即视为未连接，给出可操作的提示
    let options = options_r.map_err(|e| {
        if e.contains("404") {
            anyhow!(
                "本地 SD WebUI 未开启 API 接口 (HTTP 404)：请在 webui-user.bat 的 COMMANDLINE_ARGS 中添加 --api 后重启"
            )
        } else {
            anyhow!(
                "无法连接本地 SD WebUI ({})：请确认已启动 WebUI / Forge 并在启动参数中添加 --api（{}）",
                base,
                e
            )
        }
    })?;

    let model = options
        .get("sd_model_checkpoint")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate(s, 64))
        .unwrap_or_default();

    let (vram_label, device_label) = memory_r
        .ok()
        .and_then(|memory| parse_sd_memory_info(&memory))
        .unwrap_or_default();

    let queue_label = queue_r
        .ok()
        .and_then(|q| {
            let running = q.get("queue_running").and_then(|v| v.as_u64()).unwrap_or(0);
            let pending = q.get("queue_pending").and_then(|v| v.as_u64()).unwrap_or(0);
            (running + pending > 0).then(|| format!("队列 {}", running + pending))
        })
        .or_else(|| {
            progress_r.ok().and_then(|p| {
                let job_count = p
                    .get("state")
                    .and_then(|s| s.get("job_count"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if job_count > 0 {
                    return Some(format!("队列 {}", job_count));
                }
                let prog = p.get("progress").and_then(|v| v.as_f64()).unwrap_or(0.0);
                (prog > 0.0).then(|| format!("生成中 {:.0}%", (prog * 100.0).clamp(1.0, 99.0)))
            })
        })
        .unwrap_or_default();

    // 胶囊空间有限且旁边已有 SD 图标与名称，summary 不加前缀，优先保证显存数字完整可见
    let summary = if vram_label.is_empty() {
        "已连接".to_string()
    } else {
        vram_label.clone()
    };

    let mut detail_parts = vec![format!("服务地址：{}", base)];
    if !model.is_empty() {
        detail_parts.push(format!("模型：{}", model));
    }
    if !device_label.is_empty() {
        detail_parts.push(format!("设备：{}", device_label));
    }
    if !vram_label.is_empty() {
        detail_parts.push(vram_label);
    }
    if !queue_label.is_empty() {
        detail_parts.push(queue_label);
    }

    Ok(ProviderBalance {
        supported: true,
        summary,
        detail: detail_parts.join(" · "),
        checked_at,
    })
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
pub(super) fn inject_sd_loras_into_prompt(prompt: &str, loras: &[SdLoraSelection]) -> String {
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
        appended.push(format!(
            "<lora:{}:{}>",
            name,
            if w_str.is_empty() { "0" } else { &w_str }
        ));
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

pub(super) fn align_to_8(v: u32) -> u32 {
    ((v.max(64) + 4) / 8) * 8
}

pub(super) fn compute_sd_dimensions(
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

pub(super) async fn generate_sd_webui(
    profile: &ProviderProfile,
    model: &str,
    req: &GenerateRequest,
    input_images: &[(String, String, Vec<u8>)],
    mask_png: Option<&[u8]>,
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
            if let Some(mask_bytes) = mask_png {
                if AppStorage::mask_has_transparency(mask_bytes) {
                    let mask_b64 = base64::engine::general_purpose::STANDARD.encode(mask_bytes);
                    obj.insert("mask".to_string(), Value::String(mask_b64));
                    obj.insert("inpainting_mask_invert".to_string(), json!(0));
                    obj.insert("inpainting_fill".to_string(), json!(1));
                    obj.insert(
                        "mask_blur".to_string(),
                        json!(req.mask_feather_px.unwrap_or(8).clamp(0, 64)),
                    );
                }
            }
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
            obj.insert(
                "hr_second_pass_steps".to_string(),
                json!((steps / 2).max(10)),
            );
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
            obj.insert(
                "override_settings_restore_afterwards".to_string(),
                json!(false),
            );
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
