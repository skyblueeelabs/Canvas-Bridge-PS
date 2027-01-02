use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use reqwest::multipart::{Form, Part};
use reqwest::Client;
use serde_json::{json, Value};
use tokio::task::JoinSet;

use crate::models::{GenerateRequest, ProviderProfile};

use super::gemini::{closest_aspect_ratio, GEMINI_ASPECT_RATIOS};
use super::{
    download_image_bytes, extract_error_message, normalize_to_png_async, truncate, DecodedImage,
    TIMEOUT_IMAGE_GEN, TIMEOUT_MODELS,
};

pub(super) const RUNNINGHUB_MAX_POLL_ATTEMPTS: usize = 110;

/// 自适应轮询间隔：前期更灵敏，中后期渐进退避降低无效尾部等待
pub(super) fn runninghub_poll_delay(attempt: usize) -> Duration {
    match attempt {
        0..=2 => Duration::from_millis(800),
        3..=6 => Duration::from_millis(1200),
        7..=14 => Duration::from_millis(1800),
        _ => Duration::from_millis(2500),
    }
}

pub(super) fn normalize_runninghub_origin(base_url: &str) -> String {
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

pub(super) fn runninghub_host_header(origin: &str) -> Option<String> {
    let parsed = url::Url::parse(origin).ok()?;
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => Some(format!("{}:{}", host, port)),
        None => Some(host.to_string()),
    }
}

pub(super) fn runninghub_image_url(origin: &str, uploaded: &str) -> String {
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

pub(super) fn parse_runninghub_webapp_spec(auth_code: &str) -> (String, String, String) {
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

pub(super) fn extract_json_id_str(v: &Value) -> Option<String> {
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

pub(super) fn extract_runninghub_task_id(json: &Value) -> Option<String> {
    json.get("taskId")
        .and_then(extract_json_id_str)
        .or_else(|| {
            json.get("data")
                .and_then(|d| d.get("taskId"))
                .and_then(extract_json_id_str)
        })
}

pub(super) fn extract_runninghub_output_urls(json: &Value) -> Vec<String> {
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

pub(super) fn extract_runninghub_error(json: &Value, fallback_text: &str) -> String {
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
        .and_then(|f| {
            f.as_str()
                .or_else(|| f.get("exception_message").and_then(|v| v.as_str()))
        })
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

pub(super) async fn upload_runninghub_image(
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

pub(super) async fn download_runninghub_results(
    client: &Client,
    urls: &[String],
) -> Result<Vec<DecodedImage>> {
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

pub(super) async fn run_runninghub_webapp_once(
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
            if matches!(
                upper.as_str(),
                "FAILED" | "ERROR" | "CANCELLED" | "CANCELED"
            ) {
                return Err(anyhow!(
                    "RunningHub AI App 执行失败: {}",
                    extract_runninghub_error(&v, &text)
                ));
            }
        }
    }

    Err(anyhow!("RunningHub AI App 生成超时，请稍后重试"))
}

pub(super) fn runninghub_resolution_value(tier: &str) -> Option<&'static str> {
    match tier.trim().to_ascii_lowercase().as_str() {
        "1k" => Some("1k"),
        "2k" => Some("2k"),
        "4k" => Some("4k"),
        _ => None,
    }
}

pub(super) fn extract_runninghub_route_spec(raw_model: &str) -> &str {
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

pub(super) fn resolve_runninghub_v2_slug(model: &str) -> (&str, bool) {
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

pub(super) async fn run_runninghub_openapi_v2_once(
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
        let action = if prefer_edit {
            "edit"
        } else {
            "image-to-image"
        };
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
        let explicit_aspect = (!req.aspect_ratio.trim().is_empty()
            && req.aspect_ratio.trim() != "auto")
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
        let fallback_action = if prefer_edit {
            "image-to-image"
        } else {
            "edit"
        };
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
            .or_else(|| {
                v.get("data")
                    .and_then(|d| d.get("status"))
                    .and_then(|s| s.as_str())
            })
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

pub(super) async fn generate_runninghub(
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
        let uploaded =
            upload_runninghub_image(client, &origin, &api_key, fname, mime, bytes).await?;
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
