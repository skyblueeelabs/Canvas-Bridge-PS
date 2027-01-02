use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use chrono::Utc;
use futures_util::StreamExt;
use image::ImageEncoder;
use reqwest::multipart::{Form, Part};
use reqwest::Client;
use serde_json::{json, Map, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{HeaderValue, AUTHORIZATION};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use crate::models::{
    ComfyModelCatalog, ComfyModelLoaderRef, ComfyNodeFieldRef, ComfyWorkflowFieldInfo,
    ComfyWorkflowInspectResult, ComfyWorkflowItem, ComfyWorkflowMapping, ComfyWorkflowNodeSummary,
    GenerateRequest, ProviderBalance, ProviderProfile,
};

use super::{
    compute_size_for_aspect, describe_reqwest_error, extract_error_message, normalize_base,
    normalize_to_png_async, truncate, DecodedImage,
};

const COMFY_DEFAULT_BASE: &str = "http://127.0.0.1:8188";
const COMFY_TIMEOUT_HTTP: Duration = Duration::from_secs(30);
const COMFY_TIMEOUT_RUN: Duration = Duration::from_secs(600);

fn comfy_route_url(base: &str, endpoint: &str, api_prefix: bool) -> String {
    let endpoint = endpoint.trim_start_matches('/');
    if api_prefix {
        format!("{}/api/{}", base, endpoint)
    } else {
        format!("{}/{}", base, endpoint)
    }
}

async fn comfy_get_response(
    client: &Client,
    base: &str,
    api_key: &str,
    endpoint: &str,
) -> Result<reqwest::Response> {
    let url = comfy_route_url(base, endpoint, true);
    let response = attach_comfy_auth(client.get(&url), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "ComfyUI 请求失败: {}",
                describe_reqwest_error(&e, Some(&url))
            )
        })?;
    if response.status() != reqwest::StatusCode::NOT_FOUND {
        return Ok(response);
    }
    let legacy_url = comfy_route_url(base, endpoint, false);
    attach_comfy_auth(client.get(&legacy_url), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "ComfyUI 请求失败: {}",
                describe_reqwest_error(&e, Some(&legacy_url))
            )
        })
}

async fn comfy_post_json_response(
    client: &Client,
    base: &str,
    api_key: &str,
    endpoint: &str,
    payload: &Value,
) -> Result<reqwest::Response> {
    let url = comfy_route_url(base, endpoint, true);
    let response = attach_comfy_auth(client.post(&url).json(payload), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "ComfyUI 请求失败: {}",
                describe_reqwest_error(&e, Some(&url))
            )
        })?;
    if response.status() != reqwest::StatusCode::NOT_FOUND {
        return Ok(response);
    }
    let legacy_url = comfy_route_url(base, endpoint, false);
    attach_comfy_auth(client.post(&legacy_url).json(payload), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "ComfyUI 请求失败: {}",
                describe_reqwest_error(&e, Some(&legacy_url))
            )
        })
}

async fn comfy_post_empty_response(
    client: &Client,
    base: &str,
    api_key: &str,
    endpoint: &str,
) -> Result<reqwest::Response> {
    let url = comfy_route_url(base, endpoint, true);
    let response = attach_comfy_auth(client.post(&url), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "ComfyUI 请求失败: {}",
                describe_reqwest_error(&e, Some(&url))
            )
        })?;
    if response.status() != reqwest::StatusCode::NOT_FOUND {
        return Ok(response);
    }
    let legacy_url = comfy_route_url(base, endpoint, false);
    attach_comfy_auth(client.post(&legacy_url), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "ComfyUI 请求失败: {}",
                describe_reqwest_error(&e, Some(&legacy_url))
            )
        })
}

fn extract_comfy_choices(info: &Value, class_name: &str, field: &str) -> Vec<String> {
    let input = info
        .get(class_name)
        .and_then(|node| node.get("input"))
        .and_then(|input| input.get("required"))
        .and_then(|required| required.get(field))
        .or_else(|| {
            info.get(class_name)
                .and_then(|node| node.get("input"))
                .and_then(|input| input.get("optional"))
                .and_then(|optional| optional.get(field))
        });
    input
        .and_then(Value::as_array)
        .and_then(|tuple| tuple.first())
        .and_then(Value::as_array)
        .map(|choices| {
            choices
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn append_unique(target: &mut Vec<String>, values: Vec<String>) {
    for value in values {
        if !target.iter().any(|existing| existing == &value) {
            target.push(value);
        }
    }
    target.sort_unstable();
}

fn merge_comfy_catalog_node(catalog: &mut ComfyModelCatalog, info: &Value, class_name: &str) {
    match class_name {
        "CheckpointLoaderSimple" | "CheckpointLoader" => append_unique(
            &mut catalog.checkpoints,
            extract_comfy_choices(info, class_name, "ckpt_name"),
        ),
        "UNETLoader" => append_unique(
            &mut catalog.unets,
            extract_comfy_choices(info, class_name, "unet_name"),
        ),
        "VAELoader" => append_unique(
            &mut catalog.vaes,
            extract_comfy_choices(info, class_name, "vae_name"),
        ),
        "DualCLIPLoader" => {
            append_unique(
                &mut catalog.clips,
                extract_comfy_choices(info, class_name, "clip_name1"),
            );
            append_unique(
                &mut catalog.clips,
                extract_comfy_choices(info, class_name, "clip_name2"),
            );
        }
        "CLIPLoader" => append_unique(
            &mut catalog.clips,
            extract_comfy_choices(info, class_name, "clip_name"),
        ),
        "KSampler" => {
            append_unique(
                &mut catalog.samplers,
                extract_comfy_choices(info, class_name, "sampler_name"),
            );
            append_unique(
                &mut catalog.schedulers,
                extract_comfy_choices(info, class_name, "scheduler"),
            );
        }
        _ => {}
    }
}

fn extract_comfy_catalog(info: &Value) -> ComfyModelCatalog {
    let mut catalog = ComfyModelCatalog::default();
    for class_name in [
        "CheckpointLoaderSimple",
        "CheckpointLoader",
        "UNETLoader",
        "VAELoader",
        "DualCLIPLoader",
        "CLIPLoader",
        "KSampler",
    ] {
        merge_comfy_catalog_node(&mut catalog, info, class_name);
    }
    catalog
}

pub async fn fetch_comfy_catalog(
    proxy_client: &Client,
    profile: &ProviderProfile,
) -> Result<ComfyModelCatalog> {
    let base = normalize_comfy_base(&profile.base_url);
    let client = build_comfy_client(&base, Duration::from_secs(12), Some(proxy_client))?;
    let classes = [
        "CheckpointLoaderSimple",
        "CheckpointLoader",
        "UNETLoader",
        "VAELoader",
        "DualCLIPLoader",
        "CLIPLoader",
        "KSampler",
    ];
    let mut catalog = ComfyModelCatalog::default();
    for class_name in classes {
        let response = comfy_get_response(
            &client,
            &base,
            &profile.api_key,
            &format!("object_info/{}", class_name),
        )
        .await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            let full = comfy_get_response(&client, &base, &profile.api_key, "object_info").await?;
            if !full.status().is_success() {
                let status = full.status();
                let body = full.text().await.unwrap_or_default();
                return Err(anyhow!(
                    "读取 ComfyUI 模型目录失败 ({}): {}",
                    status,
                    extract_error_message(&body)
                ));
            }
            let info = full
                .json::<Value>()
                .await
                .context("ComfyUI /object_info 返回非 JSON")?;
            return Ok(extract_comfy_catalog(&info));
        }
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "读取 ComfyUI {} 模型目录失败 ({}): {}",
                class_name,
                status,
                extract_error_message(&body)
            ));
        }
        let info = response
            .json::<Value>()
            .await
            .context("ComfyUI object_info 节点响应不是 JSON")?;
        merge_comfy_catalog_node(&mut catalog, &info, class_name);
    }
    Ok(catalog)
}

pub type ProgressCallback = Arc<dyn Fn(String) + Send + Sync>;
pub type PromptSubmittedCallback = Arc<dyn Fn(String, String, String) + Send + Sync>;

/// 判断 ComfyUI 地址是否为本地/私有网络主机（本机、回环、局域网、链路本地、CGNAT/Tailscale、ULA 或 mDNS）
pub fn is_local_or_private_host(base_url: &str) -> bool {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) => {
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || {
                let octets = ip.octets();
                octets[0] == 100 && (64..=127).contains(&octets[1])
            }
        }
        Some(url::Host::Ipv6(ip)) => {
            if ip.is_loopback() {
                return true;
            }
            let segments = ip.segments();
            (segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80
        }
        Some(url::Host::Domain(domain)) => {
            let host = domain.to_ascii_lowercase();
            host == "localhost" || host.ends_with(".local")
        }
        None => false,
    }
}

/// 仅当直连（本地/私网或未启用代理）时才允许使用原始 WebSocket；公网代理场景走 HTTP 轮询
pub(super) fn can_use_raw_comfy_ws(base_url: &str, proxy_active: bool) -> bool {
    !proxy_active || is_local_or_private_host(base_url)
}

pub(super) fn build_comfy_client(
    base_url: &str,
    timeout: Duration,
    proxy_client: Option<&Client>,
) -> Result<Client> {
    if !is_local_or_private_host(base_url) {
        // 远程/公网 ComfyUI 复用上游传入的代理感知客户端（或按系统代理构建）
        if let Some(client) = proxy_client {
            return Ok(client.clone());
        }
        return Client::builder()
            .timeout(timeout)
            .build()
            .context("构建 ComfyUI 代理客户端失败");
    }
    // 本地/局域网 ComfyUI 强制直连 no_proxy，避免系统代理拦截 127.0.0.1:8188
    Client::builder()
        .no_proxy()
        .timeout(timeout)
        .build()
        .context("构建 ComfyUI 直连客户端失败")
}

pub(super) fn normalize_comfy_base(raw: &str) -> String {
    let base = normalize_base(raw);
    if base.is_empty() {
        COMFY_DEFAULT_BASE.to_string()
    } else {
        base
    }
}

fn build_auth_header_value(api_key: &str) -> Option<String> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains(':') && !trimmed.to_ascii_lowercase().starts_with("bearer ") {
        let b64 = base64::engine::general_purpose::STANDARD.encode(trimmed.as_bytes());
        Some(format!("Basic {}", b64))
    } else if trimmed.to_ascii_lowercase().starts_with("bearer ")
        || trimmed.to_ascii_lowercase().starts_with("basic ")
    {
        Some(trimmed.to_string())
    } else {
        Some(format!("Bearer {}", trimmed))
    }
}

pub(super) fn attach_comfy_auth(
    builder: reqwest::RequestBuilder,
    api_key: &str,
) -> reqwest::RequestBuilder {
    match build_auth_header_value(api_key) {
        Some(val) => builder.header(reqwest::header::AUTHORIZATION, val),
        None => builder,
    }
}

fn build_comfy_ws_url(base: &str, client_id: &str) -> Result<String> {
    let parsed =
        reqwest::Url::parse(base).with_context(|| format!("ComfyUI 地址无效: {}", base))?;
    let ws_scheme = match parsed.scheme() {
        "https" => "wss",
        "http" => "ws",
        "wss" => "wss",
        "ws" => "ws",
        other => return Err(anyhow!("不支持的 ComfyUI 协议: {}", other)),
    };
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow!("ComfyUI 地址缺少主机名: {}", base))?;
    let mut url = format!("{}://{}", ws_scheme, host);
    if let Some(port) = parsed.port() {
        url.push_str(&format!(":{}", port));
    }
    let path = parsed.path().trim_end_matches('/');
    if !path.is_empty() {
        url.push_str(path);
    }
    url.push_str(&format!("/ws?clientId={}", client_id));
    Ok(url)
}

fn extract_prompt_from_text_chunk(chunk_data: &[u8]) -> Option<String> {
    let nul_pos = chunk_data.iter().position(|&b| b == 0)?;
    let key = std::str::from_utf8(&chunk_data[..nul_pos]).ok()?;
    if key != "prompt" {
        return None;
    }
    let val = std::str::from_utf8(&chunk_data[nul_pos + 1..]).ok()?;
    let trimmed = val.trim();
    if trimmed.starts_with('{') {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn extract_prompt_from_itxt_chunk(chunk_data: &[u8]) -> Option<String> {
    let key_end = chunk_data.iter().position(|&b| b == 0)?;
    let key = std::str::from_utf8(&chunk_data[..key_end]).ok()?;
    if key != "prompt" {
        return None;
    }
    let mut pos = key_end + 1;
    if pos + 2 > chunk_data.len() {
        return None;
    }
    let compression_flag = chunk_data[pos];
    // 跳过 compression flag(1 byte) 与 compression method(1 byte)
    pos += 2;
    if compression_flag != 0 {
        return None;
    }
    // 跳过 language tag 与 translated keyword（均以 NUL 结尾）
    let lang_end_rel = chunk_data[pos..].iter().position(|&b| b == 0)?;
    pos += lang_end_rel + 1;
    let translated_end_rel = chunk_data[pos..].iter().position(|&b| b == 0)?;
    pos += translated_end_rel + 1;
    let val = std::str::from_utf8(&chunk_data[pos..]).ok()?;
    let trimmed = val.trim();
    if trimmed.starts_with('{') {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// 从 ComfyUI 生成的 PNG 元数据（tEXt / 未压缩 iTXt chunk 中的 `prompt`）中提取标准 API 格式 JSON
pub fn extract_prompt_json_from_png(bytes: &[u8]) -> Option<String> {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 16 || bytes[..8] != PNG_SIG {
        return None;
    }
    let mut offset = 8usize;
    while offset + 12 <= bytes.len() {
        let len = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let chunk_type = &bytes[offset + 4..offset + 8];
        let data_start = offset + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > bytes.len() {
            break;
        }
        if chunk_type == b"tEXt" || chunk_type == b"iTXt" {
            let chunk_data = &bytes[data_start..data_end];
            let extracted = if chunk_type == b"tEXt" {
                extract_prompt_from_text_chunk(chunk_data)
            } else {
                extract_prompt_from_itxt_chunk(chunk_data)
            };
            if let Some(val) = extracted {
                return Some(val);
            }
        } else if chunk_type == b"IEND" {
            break;
        }
        offset = data_end + 4;
    }
    None
}

fn is_link_value(v: &Value) -> Option<String> {
    let arr = v.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    let target_id = match &arr[0] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if arr[1].is_u64() || arr[1].is_i64() {
        Some(target_id)
    } else {
        None
    }
}

fn node_title(node: &Map<String, Value>, id: &str) -> String {
    if let Some(title) = node
        .get("_meta")
        .and_then(|m| m.get("title"))
        .and_then(|t| t.as_str())
    {
        let t = title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    node.get("class_type")
        .and_then(|c| c.as_str())
        .unwrap_or(id)
        .to_string()
}

fn is_output_class(class_type: &str) -> bool {
    let lower = class_type.to_ascii_lowercase();
    lower.contains("saveimage")
        || lower.contains("previewimage")
        || lower.contains("imagesave")
        || lower == "save_image"
}

fn is_image_load_class(class_type: &str) -> bool {
    let lower = class_type.to_ascii_lowercase();
    lower == "loadimage"
        || lower == "loadimagemask"
        || lower == "loadimageoutput"
        || lower.contains("loadimage")
}

fn is_mask_image_node(class_type: &str, title: &str) -> bool {
    let lower_cls = class_type.to_ascii_lowercase();
    if lower_cls.contains("loadimagemask") {
        return true;
    }
    if lower_cls != "loadimage" {
        return false;
    }
    let lower_title = title.to_ascii_lowercase();
    lower_title.contains("mask")
        || lower_title.contains("蒙版")
        || lower_title.contains("遮罩")
}

fn is_sampler_class(class_type: &str) -> bool {
    let lower = class_type.to_ascii_lowercase();
    (lower.contains("ksampler") && !lower.contains("ksamplerselect"))
        || lower.contains("samplercustom")
}

fn find_prompt_field_in_node(node: &Map<String, Value>) -> Option<String> {
    let inputs = node.get("inputs")?.as_object()?;
    let preferred = [
        "text", "prompt", "t5xxl", "clip_l", "string", "value", "text_g", "text_l",
    ];
    for key in preferred {
        if let Some(v) = inputs.get(key) {
            if v.is_string() {
                return Some(key.to_string());
            }
        }
    }
    None
}

/// 从给定节点 ID 向上游追溯（最多 6 跳）寻找字符串提示词节点
fn trace_upstream_prompt(
    graph: &Map<String, Value>,
    start_id: &str,
    depth: usize,
    visited: &mut HashSet<String>,
) -> Option<ComfyNodeFieldRef> {
    if depth > 6 || !visited.insert(start_id.to_string()) {
        return None;
    }
    let node = graph.get(start_id)?.as_object()?;
    let class_type = node
        .get("class_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let lower = class_type.to_ascii_lowercase();

    // 优先认标准文本编码或字符串输入节点
    if lower.contains("cliptextencode")
        || lower.contains("textencode")
        || lower.contains("prompt")
        || lower.contains("string")
        || lower.contains("primitive")
    {
        if let Some(field) = find_prompt_field_in_node(node) {
            return Some(ComfyNodeFieldRef {
                node_id: start_id.to_string(),
                field,
            });
        }
    }

    // 否则继续沿常见 conditioning / text 连线向上游追
    if let Some(inputs) = node.get("inputs").and_then(|v| v.as_object()) {
        let link_keys = [
            "text",
            "prompt",
            "conditioning",
            "positive",
            "conditioning_1",
            "conditioning_to",
            "string",
            "value",
        ];
        for key in link_keys {
            if let Some(v) = inputs.get(key) {
                if let Some(upstream_id) = is_link_value(v) {
                    if let Some(found) =
                        trace_upstream_prompt(graph, &upstream_id, depth + 1, visited)
                    {
                        return Some(found);
                    }
                }
            }
        }
    }

    None
}

fn trace_upstream_image(graph: &Map<String, Value>, start_id: &str) -> Option<ComfyNodeFieldRef> {
    let mut pending = vec![start_id.to_string()];
    let mut visited = HashSet::new();
    while let Some(node_id) = pending.pop() {
        if !visited.insert(node_id.clone()) {
            continue;
        }
        let Some(node) = graph.get(&node_id).and_then(Value::as_object) else {
            continue;
        };
        let class_type = node.get("class_type").and_then(Value::as_str).unwrap_or("");
        let inputs = node.get("inputs").and_then(Value::as_object);
        if !is_mask_image_node(class_type, &node_title(node, &node_id))
            && is_image_load_class(class_type)
            && inputs
                .and_then(|input| input.get("image"))
                .and_then(Value::as_str)
                .is_some()
        {
            return Some(ComfyNodeFieldRef {
                node_id,
                field: "image".to_string(),
            });
        }
        if let Some(inputs) = inputs {
            let mut keys: Vec<_> = inputs.keys().collect();
            // Prefer the conditioning chain over a nearer secondary reference latent.
            keys.sort_by(|left, right| right.cmp(left));
            for key in keys {
                if let Some(upstream) = inputs.get(key).and_then(is_link_value) {
                    pending.push(upstream);
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone)]
struct ReferenceLatentContext {
    guider_id: String,
    positive_id: String,
    negative_id: String,
    vae_link: Value,
}

fn reference_latent_chain_vae(
    graph: &Map<String, Value>,
    tail_id: &str,
) -> Option<(String, Value)> {
    let mut current_id = tail_id.to_string();
    let mut visited = HashSet::new();
    let mut shared_vae: Option<Value> = None;

    loop {
        if !visited.insert(current_id.clone()) {
            return None;
        }
        let node = graph.get(&current_id)?.as_object()?;
        let class_type = node.get("class_type").and_then(Value::as_str)?;
        if !class_type.eq_ignore_ascii_case("ReferenceLatent") {
            return None;
        }
        let inputs = node.get("inputs")?.as_object()?;
        let latent_id = is_link_value(inputs.get("latent")?)?;
        let latent_node = graph.get(&latent_id)?.as_object()?;
        let latent_class = latent_node.get("class_type").and_then(Value::as_str)?;
        if !latent_class.eq_ignore_ascii_case("VAEEncode") {
            return None;
        }
        let vae_link = latent_node.get("inputs")?.as_object()?.get("vae")?.clone();
        is_link_value(&vae_link)?;
        if shared_vae
            .as_ref()
            .map(|previous| previous != &vae_link)
            .unwrap_or(false)
        {
            return None;
        }
        shared_vae = Some(vae_link);

        match inputs.get("conditioning").and_then(is_link_value) {
            Some(upstream_id)
                if graph
                    .get(&upstream_id)
                    .and_then(|upstream| upstream.get("class_type"))
                    .and_then(Value::as_str)
                    .map(|kind| kind.eq_ignore_ascii_case("ReferenceLatent"))
                    .unwrap_or(false) =>
            {
                current_id = upstream_id;
            }
            _ => return Some((current_id, shared_vae?)),
        }
    }
}

fn detect_reference_latent_context(
    graph: &Map<String, Value>,
    sampler_id: &str,
) -> Option<ReferenceLatentContext> {
    let sampler_inputs = graph.get(sampler_id)?.get("inputs")?.as_object()?;
    let guider_id = is_link_value(sampler_inputs.get("guider")?)?;
    let guider = graph.get(&guider_id)?.as_object()?;
    if !guider
        .get("class_type")
        .and_then(Value::as_str)?
        .eq_ignore_ascii_case("CFGGuider")
    {
        return None;
    }
    let guider_inputs = guider.get("inputs")?.as_object()?;
    let positive_id = is_link_value(guider_inputs.get("positive")?)?;
    let negative_id = is_link_value(guider_inputs.get("negative")?)?;
    let (_, positive_vae) = reference_latent_chain_vae(graph, &positive_id)?;
    let (_, negative_vae) = reference_latent_chain_vae(graph, &negative_id)?;
    if positive_vae != negative_vae {
        return None;
    }
    Some(ReferenceLatentContext {
        guider_id,
        positive_id,
        negative_id,
        vae_link: positive_vae,
    })
}

fn upstream_node_ids(
    graph: &Map<String, Value>,
    start_ids: impl IntoIterator<Item = String>,
) -> HashSet<String> {
    let mut pending: VecDeque<String> = start_ids.into_iter().collect();
    let mut visited = HashSet::new();
    while let Some(node_id) = pending.pop_front() {
        if !visited.insert(node_id.clone()) {
            continue;
        }
        if let Some(inputs) = graph
            .get(&node_id)
            .and_then(|node| node.get("inputs"))
            .and_then(Value::as_object)
        {
            for value in inputs.values() {
                if let Some(upstream_id) = is_link_value(value) {
                    pending.push_back(upstream_id);
                }
            }
        }
    }
    visited
}

fn output_connected_primary_sampler(
    graph: &Map<String, Value>,
    nodes: &[ComfyWorkflowNodeSummary],
) -> Option<String> {
    let mut output_ids: Vec<String> = nodes
        .iter()
        .filter(|node| node.class_type.to_ascii_lowercase().contains("saveimage"))
        .map(|node| node.node_id.clone())
        .collect();
    if output_ids.is_empty() {
        output_ids = nodes
            .iter()
            .filter(|node| node.is_output)
            .map(|node| node.node_id.clone())
            .collect();
    }
    output_ids.sort_by(|a, b| node_id_sort_key(a).cmp(&node_id_sort_key(b)));

    for output_id in output_ids {
        let mut pending = VecDeque::from([output_id]);
        let mut visited = HashSet::new();
        while let Some(node_id) = pending.pop_front() {
            if !visited.insert(node_id.clone()) {
                continue;
            }
            let Some(node) = graph.get(&node_id) else {
                continue;
            };
            let class_type = node.get("class_type").and_then(Value::as_str).unwrap_or("");
            if is_sampler_class(class_type) {
                return Some(node_id);
            }
            if let Some(inputs) = node.get("inputs").and_then(Value::as_object) {
                for value in inputs.values() {
                    if let Some(upstream_id) = is_link_value(value) {
                        pending.push_back(upstream_id);
                    }
                }
            }
        }
    }

    nodes
        .iter()
        .filter(|node| is_sampler_class(&node.class_type))
        .min_by(|a, b| node_id_sort_key(&a.node_id).cmp(&node_id_sort_key(&b.node_id)))
        .map(|node| node.node_id.clone())
}

fn node_id_sort_key(id: &str) -> (u8, u64, String) {
    match id.parse::<u64>() {
        Ok(number) => (0, number, String::new()),
        Err(_) => (1, 0, id.to_string()),
    }
}

fn detect_primary_image(graph: &Map<String, Value>, sampler_id: &str) -> Option<ComfyNodeFieldRef> {
    let inputs = graph.get(sampler_id)?.get("inputs")?.as_object()?;
    let sampler_upstream = inputs
        .get("latent_image")
        .and_then(is_link_value)
        .map(|latent_id| upstream_node_ids(graph, [latent_id]));
    for node_id in sorted_node_ids(graph) {
        let Some(node) = graph.get(&node_id).and_then(Value::as_object) else {
            continue;
        };
        let is_size_node = node
            .get("class_type")
            .and_then(Value::as_str)
            .map(|kind| kind.eq_ignore_ascii_case("GetImageSize"))
            .unwrap_or(false);
        if !is_size_node
            || sampler_upstream
                .as_ref()
                .map(|ids| !ids.contains(&node_id))
                .unwrap_or(false)
        {
            continue;
        }
        if let Some(image_id) = node
            .get("inputs")
            .and_then(Value::as_object)
            .and_then(|size_inputs| size_inputs.get("image"))
            .and_then(is_link_value)
        {
            if let Some(image) = trace_upstream_image(graph, &image_id) {
                return Some(image);
            }
        }
    }

    if let Some(guider_id) = inputs.get("guider").and_then(is_link_value) {
        let guider_inputs = graph
            .get(&guider_id)
            .and_then(|node| node.get("inputs"))
            .and_then(Value::as_object);
        if let Some(positive_id) = guider_inputs
            .and_then(|guider| guider.get("positive"))
            .and_then(is_link_value)
        {
            if let Some((root_id, _)) = reference_latent_chain_vae(graph, &positive_id) {
                if let Some(image) = trace_upstream_image(graph, &root_id) {
                    return Some(image);
                }
            }
        }
    }

    if let Some(guider_id) = inputs.get("guider").and_then(is_link_value) {
        for key in ["positive", "conditioning"] {
            if let Some(conditioning_id) = graph
                .get(&guider_id)
                .and_then(|node| node.get("inputs"))
                .and_then(|node_inputs| node_inputs.get(key))
                .and_then(is_link_value)
            {
                if let Some(image) = trace_upstream_image(graph, &conditioning_id) {
                    return Some(image);
                }
            }
        }
    }
    for key in ["positive", "latent_image"] {
        if let Some(upstream_id) = inputs.get(key).and_then(is_link_value) {
            if let Some(image) = trace_upstream_image(graph, &upstream_id) {
                return Some(image);
            }
        }
    }
    None
}

fn find_numeric_input(
    graph: &Map<String, Value>,
    node_id: &str,
    field_names: &[&str],
) -> Option<ComfyNodeFieldRef> {
    let inputs = graph.get(node_id)?.get("inputs")?.as_object()?;
    field_names.iter().find_map(|field| {
        inputs
            .get(*field)
            .filter(|value| value.is_number())
            .map(|_| ComfyNodeFieldRef {
                node_id: node_id.to_string(),
                field: (*field).to_string(),
            })
    })
}

fn find_linked_class_node(
    graph: &Map<String, Value>,
    link: Option<&Value>,
    class_hint: &str,
) -> Option<String> {
    let start_id = is_link_value(link?)?;
    let mut pending = VecDeque::from([start_id]);
    let mut visited = HashSet::new();
    while let Some(node_id) = pending.pop_front() {
        if !visited.insert(node_id.clone()) {
            continue;
        }
        let Some(node) = graph.get(&node_id) else {
            continue;
        };
        if node
            .get("class_type")
            .and_then(Value::as_str)
            .map(|class_type| class_type.to_ascii_lowercase().contains(class_hint))
            .unwrap_or(false)
        {
            return Some(node_id);
        }
        if let Some(inputs) = node.get("inputs").and_then(Value::as_object) {
            for value in inputs.values() {
                if let Some(upstream_id) = is_link_value(value) {
                    pending.push_back(upstream_id);
                }
            }
        }
    }
    None
}

fn detect_primary_sampler_mapping(
    graph: &Map<String, Value>,
    sampler_id: &str,
) -> ComfyWorkflowMapping {
    let mut mapping = ComfyWorkflowMapping::default();
    let Some(sampler) = graph.get(sampler_id).and_then(Value::as_object) else {
        return mapping;
    };
    let Some(inputs) = sampler.get("inputs").and_then(Value::as_object) else {
        return mapping;
    };

    let guider_id = inputs.get("guider").and_then(is_link_value);
    let guider_inputs = guider_id
        .as_ref()
        .and_then(|id| graph.get(id))
        .and_then(|node| node.get("inputs"))
        .and_then(Value::as_object);

    let find_string = |node_id: &str, field_names: &[&str]| {
        let node_inputs = graph.get(node_id)?.get("inputs")?.as_object()?;
        field_names.iter().find_map(|field| {
            node_inputs
                .get(*field)
                .filter(|value| value.is_string())
                .map(|_| ComfyNodeFieldRef {
                    node_id: node_id.to_string(),
                    field: (*field).to_string(),
                })
        })
    };
    mapping.sampler = find_string(sampler_id, &["sampler_name"]).or_else(|| {
        let sampler_node_id =
            find_linked_class_node(graph, inputs.get("sampler"), "ksamplerselect")?;
        find_string(&sampler_node_id, &["sampler_name"])
    });

    mapping.seed = find_numeric_input(graph, sampler_id, &["seed", "noise_seed"]).or_else(|| {
        let noise_id = find_linked_class_node(graph, inputs.get("noise"), "randomnoise")?;
        find_numeric_input(graph, &noise_id, &["noise_seed"])
    });
    let scheduler_id = find_linked_class_node(graph, inputs.get("sigmas"), "scheduler");
    mapping.steps = find_numeric_input(graph, sampler_id, &["steps"]).or_else(|| {
        scheduler_id
            .as_deref()
            .and_then(|id| find_numeric_input(graph, id, &["steps"]))
    });
    mapping.denoise = find_numeric_input(graph, sampler_id, &["denoise"]).or_else(|| {
        scheduler_id
            .as_deref()
            .and_then(|id| find_numeric_input(graph, id, &["denoise"]))
    });
    mapping.cfg = find_numeric_input(graph, sampler_id, &["cfg", "guidance"]).or_else(|| {
        guider_id
            .as_deref()
            .and_then(|id| find_numeric_input(graph, id, &["cfg", "guidance"]))
    });

    for (target, field_names) in [
        (
            &mut mapping.positive_prompt,
            ["positive", "conditioning"].as_slice(),
        ),
        (&mut mapping.negative_prompt, ["negative"].as_slice()),
    ] {
        let link = field_names
            .iter()
            .find_map(|field| inputs.get(*field).and_then(is_link_value))
            .or_else(|| {
                guider_inputs.and_then(|guider| {
                    field_names
                        .iter()
                        .find_map(|field| guider.get(*field).and_then(is_link_value))
                })
            });
        if let Some(upstream_id) = link {
            let mut visited = HashSet::new();
            *target = trace_upstream_prompt(graph, &upstream_id, 0, &mut visited);
        }
    }
    if mapping.negative_prompt == mapping.positive_prompt {
        mapping.negative_prompt = None;
    }
    mapping.input_image = detect_primary_image(graph, sampler_id);
    mapping
}

fn sorted_node_ids(graph: &Map<String, Value>) -> Vec<String> {
    let mut ids: Vec<String> = graph.keys().cloned().collect();
    ids.sort_by(|a, b| match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    });
    ids
}

fn model_loader_fields(class_type: &str) -> Vec<(&'static str, &'static str)> {
    match class_type.to_ascii_lowercase().as_str() {
        "checkpointloadersimple" | "checkpointloader" => vec![("checkpoint", "ckpt_name")],
        "unetloader" => vec![("unet", "unet_name")],
        "vaeloader" => vec![("vae", "vae_name")],
        "dualcliploader" => vec![("clip", "clip_name1"), ("clip", "clip_name2")],
        "cliploader" => vec![("clip", "clip_name")],
        _ => Vec::new(),
    }
}

fn collect_model_loaders(
    graph: &Map<String, Value>,
    nodes: &[ComfyWorkflowNodeSummary],
) -> Vec<ComfyModelLoaderRef> {
    let mut loaders = Vec::new();
    for node in nodes {
        let fields = model_loader_fields(&node.class_type);
        if fields.is_empty() {
            continue;
        }
        let Some(inputs) = graph
            .get(&node.node_id)
            .and_then(|value| value.get("inputs"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        for (model_type, field) in fields {
            let Some(model_name) = inputs.get(field).and_then(Value::as_str) else {
                continue;
            };
            loaders.push(ComfyModelLoaderRef {
                node_id: node.node_id.clone(),
                class_type: node.class_type.clone(),
                field: field.to_string(),
                model_type: model_type.to_string(),
                model_name: model_name.to_string(),
            });
        }
    }
    loaders
}

fn trace_primary_model_loader(
    graph: &Map<String, Value>,
    start_id: &str,
    loaders: &[ComfyModelLoaderRef],
) -> Option<ComfyModelLoaderRef> {
    let mut pending = VecDeque::from([start_id.to_string()]);
    let mut visited = HashSet::new();
    while let Some(node_id) = pending.pop_front() {
        if !visited.insert(node_id.clone()) {
            continue;
        }
        if let Some(loader) = loaders.iter().find(|loader| {
            loader.node_id == node_id
                && (loader.model_type == "checkpoint" || loader.model_type == "unet")
        }) {
            return Some(loader.clone());
        }
        if let Some(inputs) = graph
            .get(&node_id)
            .and_then(|node| node.get("inputs"))
            .and_then(Value::as_object)
        {
            let mut keys: Vec<_> = inputs.keys().collect();
            keys.sort();
            for key in keys {
                if let Some(upstream) = inputs.get(key).and_then(is_link_value) {
                    pending.push_back(upstream);
                }
            }
        }
    }
    None
}

fn detect_primary_model_loader(
    graph: &Map<String, Value>,
    nodes: &[ComfyWorkflowNodeSummary],
    loaders: &[ComfyModelLoaderRef],
    primary_sampler_id: Option<&str>,
) -> Option<ComfyModelLoaderRef> {
    if let Some(sampler_id) = primary_sampler_id {
        let sampler_inputs = graph
            .get(sampler_id)
            .and_then(|node| node.get("inputs"))
            .and_then(Value::as_object);
        if let Some(inputs) = sampler_inputs {
            let model_inputs = inputs
                .get("model")
                .and_then(is_link_value)
                .into_iter()
                .chain(
                    inputs
                        .get("guider")
                        .and_then(is_link_value)
                        .into_iter()
                        .filter_map(|guider_id| {
                            graph
                                .get(&guider_id)
                                .and_then(|node| node.get("inputs"))
                                .and_then(|guider_inputs| guider_inputs.get("model"))
                                .and_then(is_link_value)
                        }),
                );
            for model_node_id in model_inputs {
                if let Some(loader) = trace_primary_model_loader(graph, &model_node_id, loaders) {
                    return Some(loader);
                }
            }
        }
        return None;
    }

    for sampler in nodes
        .iter()
        .filter(|node| is_sampler_class(&node.class_type))
    {
        if let Some(inputs) = graph
            .get(&sampler.node_id)
            .and_then(|node| node.get("inputs"))
            .and_then(Value::as_object)
        {
            let mut model_inputs = Vec::new();
            if let Some(model_id) = inputs.get("model").and_then(is_link_value) {
                model_inputs.push(model_id);
            }
            if let Some(guider_id) = inputs.get("guider").and_then(is_link_value) {
                if let Some(model_id) = graph
                    .get(&guider_id)
                    .and_then(|node| node.get("inputs"))
                    .and_then(|guider_inputs| guider_inputs.get("model"))
                    .and_then(is_link_value)
                {
                    model_inputs.push(model_id);
                }
            }
            for model_node_id in model_inputs {
                if let Some(loader) = trace_primary_model_loader(graph, &model_node_id, loaders) {
                    return Some(loader);
                }
            }
        }
    }
    loaders
        .iter()
        .filter(|loader| loader.model_type == "checkpoint" || loader.model_type == "unet")
        .min_by_key(|loader| {
            (
                if loader.model_type == "checkpoint" {
                    0
                } else {
                    1
                },
                loader.node_id.clone(),
            )
        })
        .cloned()
}

/// Backfills derived model and reference support metadata on older saved workflows.
/// User-authored prompt, image, sampling, and output mappings are deliberately untouched.
pub fn backfill_comfy_workflow_mapping(workflow: &mut ComfyWorkflowItem) -> bool {
    let needs_backfill = workflow.mapping.primary_model.is_none()
        || workflow.mapping.model_loaders.is_empty()
        || workflow.mapping.primary_model_type.is_none()
        || !workflow.mapping.supports_multi_reference;
    if !needs_backfill {
        return false;
    }
    let Ok(inspected) = inspect_workflow_json(&workflow.workflow_json.to_string(), None) else {
        return false;
    };
    let detected = inspected.detected_mapping;
    let mut changed = false;
    if workflow.mapping.model_loaders.is_empty() && !detected.model_loaders.is_empty() {
        workflow.mapping.model_loaders = detected.model_loaders.clone();
        changed = true;
    }
    if workflow.mapping.primary_model.is_none() && detected.primary_model.is_some() {
        workflow.mapping.primary_model = detected.primary_model.clone();
        changed = true;
    }
    if workflow.mapping.primary_model_type.is_none() {
        let primary = workflow
            .mapping
            .primary_model
            .as_ref()
            .or(detected.primary_model.as_ref());
        let model_type = primary.and_then(|reference| {
            workflow
                .mapping
                .model_loaders
                .iter()
                .find(|loader| {
                    loader.node_id == reference.node_id && loader.field == reference.field
                })
                .map(|loader| loader.model_type.clone())
                .or_else(|| {
                    detected
                        .model_loaders
                        .iter()
                        .find(|loader| {
                            loader.node_id == reference.node_id && loader.field == reference.field
                        })
                        .map(|loader| loader.model_type.clone())
                })
        });
        if let Some(model_type) = model_type {
            workflow.mapping.primary_model_type = Some(model_type);
            changed = true;
        }
    }
    if !workflow.mapping.supports_multi_reference && detected.supports_multi_reference {
        workflow.mapping.supports_multi_reference = true;
        changed = true;
    }
    changed
}

/// 校验并解析 ComfyUI API Workflow JSON，返回节点摘要与自动嗅探映射
pub fn inspect_workflow_json(
    raw_json: &str,
    suggested_name: Option<String>,
) -> Result<ComfyWorkflowInspectResult> {
    let trimmed = raw_json.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err(anyhow!("工作流 JSON 内容为空"));
    }
    let parsed: Value = serde_json::from_str(trimmed)
        .map_err(|e| anyhow!("无法解析 JSON，请确认文件格式有效: {}", e))?;

    // 兼容外层包了一层 {"prompt": {...}} 的导出形式
    let graph_val = if let Some(inner) = parsed.get("prompt").filter(|v| v.is_object()) {
        inner.clone()
    } else {
        parsed
    };

    let graph = graph_val
        .as_object()
        .ok_or_else(|| anyhow!("ComfyUI 工作流顶层必须是 JSON 对象"))?;

    // 明确识别 ComfyUI 普通 UI 格式（nodes + links）并给出一步到位的操作指引
    if graph.get("nodes").and_then(|v| v.as_array()).is_some()
        && graph.get("links").and_then(|v| v.as_array()).is_some()
    {
        return Err(anyhow!(
            "检测到 ComfyUI 普通界面格式 JSON（含 nodes/links），请先在 ComfyUI 设置中开启 Dev Mode，再点击菜单「Workflow → Export (API)」导出 API 格式 JSON 后导入（也可直接导入 ComfyUI 生成的 PNG 原图）"
        ));
    }

    let mut clean_graph = Map::new();
    let ids = sorted_node_ids(graph);
    let mut nodes: Vec<ComfyWorkflowNodeSummary> = Vec::new();

    for id in &ids {
        let Some(node_obj) = graph.get(id).and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(class_type) = node_obj.get("class_type").and_then(|v| v.as_str()) else {
            continue;
        };
        clean_graph.insert(id.clone(), Value::Object(node_obj.clone()));

        let title = node_title(node_obj, id);
        let mut fields: Vec<ComfyWorkflowFieldInfo> = Vec::new();
        if let Some(inputs) = node_obj.get("inputs").and_then(|v| v.as_object()) {
            let mut fkeys: Vec<&String> = inputs.keys().collect();
            fkeys.sort();
            for fname in fkeys {
                let Some(val) = inputs.get(fname) else {
                    continue;
                };
                // 连线型字段不作为手动标量覆盖项
                if is_link_value(val).is_some() {
                    continue;
                }
                let (vtype, preview) = match val {
                    Value::String(s) => ("string".to_string(), truncate(s, 48)),
                    Value::Number(n) => ("number".to_string(), n.to_string()),
                    Value::Bool(b) => ("boolean".to_string(), b.to_string()),
                    _ => continue,
                };
                fields.push(ComfyWorkflowFieldInfo {
                    name: fname.clone(),
                    value_type: vtype,
                    preview,
                });
            }
        }
        nodes.push(ComfyWorkflowNodeSummary {
            node_id: id.clone(),
            class_type: class_type.to_string(),
            title,
            fields,
            is_output: is_output_class(class_type),
        });
    }

    if clean_graph.is_empty() {
        return Err(anyhow!(
            "未识别到任何 ComfyUI API 节点（每个节点需包含 class_type 与 inputs），请确认使用「Export (API)」导出"
        ));
    }

    let detected_mapping = auto_detect_mapping(&clean_graph, &nodes);

    Ok(ComfyWorkflowInspectResult {
        node_count: nodes.len(),
        nodes,
        detected_mapping,
        normalized_json: Value::Object(clean_graph),
        suggested_name,
    })
}

fn auto_detect_mapping(
    graph: &Map<String, Value>,
    nodes: &[ComfyWorkflowNodeSummary],
) -> ComfyWorkflowMapping {
    let primary_sampler_id = output_connected_primary_sampler(graph, nodes);
    let mut mapping = primary_sampler_id
        .as_deref()
        .map(|sampler_id| detect_primary_sampler_mapping(graph, sampler_id))
        .unwrap_or_default();
    mapping.supports_multi_reference = primary_sampler_id
        .as_deref()
        .and_then(|sampler_id| detect_reference_latent_context(graph, sampler_id))
        .is_some();

    // 1. 通过采样器 / Guider 连线精准识别正/负提示词及采样参数
    // Prefer values tied to the output-connected sampler above. The broad scan remains a
    // compatibility fallback only for workflows without a recognizable sampling node.
    let fallback_sampler_nodes: &[ComfyWorkflowNodeSummary] = if primary_sampler_id.is_none() {
        nodes
    } else {
        &[]
    };
    for summary in fallback_sampler_nodes {
        let Some(node) = graph.get(&summary.node_id).and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(inputs) = node.get("inputs").and_then(|v| v.as_object()) else {
            continue;
        };
        let lower_cls = summary.class_type.to_ascii_lowercase();

        if is_sampler_class(&summary.class_type) || lower_cls.contains("guider") {
            if mapping.positive_prompt.is_none() {
                for key in ["positive", "conditioning"] {
                    if let Some(up_id) = inputs.get(key).and_then(is_link_value) {
                        let mut vis = HashSet::new();
                        if let Some(found) = trace_upstream_prompt(graph, &up_id, 0, &mut vis) {
                            mapping.positive_prompt = Some(found);
                            break;
                        }
                    }
                }
            }
            if mapping.negative_prompt.is_none() {
                if let Some(up_id) = inputs.get("negative").and_then(is_link_value) {
                    let mut vis = HashSet::new();
                    if let Some(found) = trace_upstream_prompt(graph, &up_id, 0, &mut vis) {
                        if mapping.positive_prompt.as_ref() != Some(&found) {
                            mapping.negative_prompt = Some(found);
                        }
                    }
                }
            }
        }

        // Seed（KSampler.seed / RandomNoise.noise_seed / KSamplerAdvanced.noise_seed）
        if mapping.seed.is_none() {
            for key in ["seed", "noise_seed"] {
                if let Some(v) = inputs.get(key) {
                    if v.is_number() {
                        mapping.seed = Some(ComfyNodeFieldRef {
                            node_id: summary.node_id.clone(),
                            field: key.to_string(),
                        });
                        break;
                    }
                }
            }
        }

        // Steps
        if mapping.steps.is_none()
            && (is_sampler_class(&summary.class_type) || lower_cls.contains("scheduler"))
        {
            if let Some(v) = inputs.get("steps") {
                if v.is_number() {
                    mapping.steps = Some(ComfyNodeFieldRef {
                        node_id: summary.node_id.clone(),
                        field: "steps".to_string(),
                    });
                }
            }
        }

        // CFG / Guidance
        if mapping.cfg.is_none()
            && (is_sampler_class(&summary.class_type)
                || lower_cls.contains("guider")
                || lower_cls.contains("guidance"))
        {
            for key in ["cfg", "guidance"] {
                if let Some(v) = inputs.get(key) {
                    if v.is_number() {
                        mapping.cfg = Some(ComfyNodeFieldRef {
                            node_id: summary.node_id.clone(),
                            field: key.to_string(),
                        });
                        break;
                    }
                }
            }
        }

        // Denoise
        if mapping.denoise.is_none()
            && (is_sampler_class(&summary.class_type) || lower_cls.contains("scheduler"))
        {
            if let Some(v) = inputs.get("denoise") {
                if v.is_number() {
                    mapping.denoise = Some(ComfyNodeFieldRef {
                        node_id: summary.node_id.clone(),
                        field: "denoise".to_string(),
                    });
                }
            }
        }
    }

    // 2. 若未能通过连线定位正/负提示词，按文本编码节点标题或顺序兜底
    if mapping.positive_prompt.is_none() {
        let mut text_refs: Vec<(String, ComfyNodeFieldRef)> = Vec::new();
        for summary in nodes {
            let lower_cls = summary.class_type.to_ascii_lowercase();
            if !(lower_cls.contains("cliptextencode") || lower_cls.contains("textencode")) {
                continue;
            }
            if let Some(node) = graph.get(&summary.node_id).and_then(|v| v.as_object()) {
                if let Some(field) = find_prompt_field_in_node(node) {
                    text_refs.push((
                        summary.title.to_ascii_lowercase(),
                        ComfyNodeFieldRef {
                            node_id: summary.node_id.clone(),
                            field,
                        },
                    ));
                }
            }
        }
        for (title, r) in &text_refs {
            if mapping.negative_prompt.is_none()
                && (title.contains("neg") || title.contains("负") || title.contains("反"))
            {
                mapping.negative_prompt = Some(r.clone());
            } else if mapping.positive_prompt.is_none() {
                mapping.positive_prompt = Some(r.clone());
            }
        }
        if mapping.negative_prompt.is_none() && text_refs.len() >= 2 {
            let candidate = text_refs[1].1.clone();
            if mapping.positive_prompt.as_ref() != Some(&candidate) {
                mapping.negative_prompt = Some(candidate);
            }
        }
    }

    // 3. 图像输入节点（主捕获图 + 可选参考图）
    if mapping.input_image.is_none() {
        mapping.input_image = primary_sampler_id
            .as_deref()
            .and_then(|sampler_id| detect_primary_image(graph, sampler_id));
    }
    let sampler_count = nodes
        .iter()
        .filter(|node| is_sampler_class(&node.class_type))
        .count();
    let image_search_ids = primary_sampler_id.as_ref().and_then(|sampler_id| {
        (mapping.supports_multi_reference || sampler_count > 1)
            .then(|| upstream_node_ids(graph, [sampler_id.clone()]))
    });
    let mut image_nodes: Vec<(String, ComfyNodeFieldRef)> = Vec::new();
    for summary in nodes {
        if image_search_ids
            .as_ref()
            .map(|ids| !ids.contains(&summary.node_id))
            .unwrap_or(false)
        {
            continue;
        }
        if !is_image_load_class(&summary.class_type) {
            continue;
        }
        if is_mask_image_node(&summary.class_type, &summary.title) {
            continue;
        }
        let Some(node) = graph.get(&summary.node_id).and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(inputs) = node.get("inputs").and_then(|v| v.as_object()) else {
            continue;
        };
        if inputs.get("image").and_then(|v| v.as_str()).is_some() {
            image_nodes.push((
                summary.title.to_ascii_lowercase(),
                ComfyNodeFieldRef {
                    node_id: summary.node_id.clone(),
                    field: "image".to_string(),
                },
            ));
        }
    }
    for (title, r) in &image_nodes {
        if mapping.input_image.as_ref() == Some(r) {
            continue;
        }
        let is_ref_hint = title.contains("ref")
            || title.contains("参考")
            || title.contains("style")
            || title.contains("风格");
        if is_ref_hint && mapping.reference_image.is_none() {
            mapping.reference_image = Some(r.clone());
        } else if mapping.input_image.is_none() {
            mapping.input_image = Some(r.clone());
        } else if mapping.reference_image.is_none() {
            mapping.reference_image = Some(r.clone());
        }
    }
    if mapping.input_image.is_none() {
        if let Some(ref_img) = mapping.reference_image.take() {
            mapping.input_image = Some(ref_img);
        }
    }

    // 3.1 蒙版图像节点：LoadImageMask 或标题含 mask / 蒙版 / 遮罩 的 LoadImage
    for summary in nodes {
        if mapping.mask_image.is_some() {
            break;
        }
        if !is_mask_image_node(&summary.class_type, &summary.title) {
            continue;
        }
        let Some(node) = graph.get(&summary.node_id).and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(inputs) = node.get("inputs").and_then(|v| v.as_object()) else {
            continue;
        };
        if inputs.get("image").and_then(|v| v.as_str()).is_some() {
            mapping.mask_image = Some(ComfyNodeFieldRef {
                node_id: summary.node_id.clone(),
                field: "image".to_string(),
            });
        }
    }

    // 4. 尺寸节点（EmptyLatentImage 等）
    let dimension_search_ids = primary_sampler_id.as_ref().and_then(|sampler_id| {
        graph
            .get(sampler_id)
            .and_then(|node| node.get("inputs"))
            .and_then(|inputs| inputs.get("latent_image"))
            .and_then(is_link_value)
            .map(|latent_id| upstream_node_ids(graph, [latent_id]))
    });
    for summary in nodes {
        if dimension_search_ids
            .as_ref()
            .map(|ids| !ids.contains(&summary.node_id))
            .unwrap_or(false)
        {
            continue;
        }
        let lower_cls = summary.class_type.to_ascii_lowercase();
        if !(lower_cls.contains("emptylatent")
            || lower_cls.contains("emptysd3")
            || lower_cls.contains("emptyflux"))
        {
            continue;
        }
        let Some(node) = graph.get(&summary.node_id).and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(inputs) = node.get("inputs").and_then(|v| v.as_object()) else {
            continue;
        };
        let dimension_ref = |field: &str| -> Option<ComfyNodeFieldRef> {
            let value = inputs.get(field)?;
            if value.is_number() {
                return Some(ComfyNodeFieldRef {
                    node_id: summary.node_id.clone(),
                    field: field.to_string(),
                });
            }
            let source_id = is_link_value(value)?;
            let source = graph.get(&source_id)?;
            let source_class = source.get("class_type").and_then(Value::as_str)?;
            if source_class.eq_ignore_ascii_case("PrimitiveInt")
                && source
                    .get("inputs")
                    .and_then(|source_inputs| source_inputs.get("value"))
                    .map(Value::is_number)
                    .unwrap_or(false)
            {
                Some(ComfyNodeFieldRef {
                    node_id: source_id,
                    field: "value".to_string(),
                })
            } else {
                None
            }
        };
        if let (Some(width), Some(height)) = (dimension_ref("width"), dimension_ref("height")) {
            mapping.width = Some(width);
            mapping.height = Some(height);
            break;
        }
    }

    // 5. 输出节点（默认留空表示自动收集所有图片输出；如果只有一个明确 SaveImage 也可自动标注方便查看）
    let save_nodes: Vec<&ComfyWorkflowNodeSummary> = nodes
        .iter()
        .filter(|n| n.class_type.to_ascii_lowercase().contains("saveimage"))
        .collect();
    if save_nodes.len() == 1 {
        mapping.output_node_id = Some(save_nodes[0].node_id.clone());
    }

    mapping.model_loaders = collect_model_loaders(graph, nodes);
    if let Some(primary) = detect_primary_model_loader(
        graph,
        nodes,
        &mapping.model_loaders,
        primary_sampler_id.as_deref(),
    ) {
        let reference = ComfyNodeFieldRef {
            node_id: primary.node_id.clone(),
            field: primary.field.clone(),
        };
        mapping.primary_model_type = Some(primary.model_type.clone());
        mapping.primary_model = Some(reference.clone());
        if primary.model_type == "checkpoint" {
            mapping.checkpoint = Some(reference);
        } else {
            mapping.unet = Some(reference);
        }
    }
    mapping.vae = mapping
        .model_loaders
        .iter()
        .find(|loader| loader.model_type == "vae")
        .map(|loader| ComfyNodeFieldRef {
            node_id: loader.node_id.clone(),
            field: loader.field.clone(),
        });
    let clip_refs: Vec<_> = mapping
        .model_loaders
        .iter()
        .filter(|loader| loader.model_type == "clip")
        .take(2)
        .map(|loader| ComfyNodeFieldRef {
            node_id: loader.node_id.clone(),
            field: loader.field.clone(),
        })
        .collect();
    mapping.clip1 = clip_refs.first().cloned();
    mapping.clip2 = clip_refs.get(1).cloned();

    mapping
}

fn builtin_workflow(id: &str, name: &str, description: &str, graph: Value) -> ComfyWorkflowItem {
    let inspected = inspect_workflow_json(&graph.to_string(), Some(name.to_string()))
        .expect("built-in ComfyUI workflow must be valid API JSON");
    ComfyWorkflowItem {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        updated_at: String::new(),
        workflow_json: inspected.normalized_json,
        mapping: inspected.detected_mapping,
    }
}

pub fn builtin_comfy_workflow_templates() -> Vec<ComfyWorkflowItem> {
    let flux2_klein_edit: Value = serde_json::from_str(include_str!(
        "../../../workflows/flux2-klein-4b-edit-starter.api.json"
    ))
    .expect("FLUX.2 Klein edit workflow JSON must be valid");
    let flux2_klein_txt2img: Value = serde_json::from_str(include_str!(
        "../../../workflows/flux2-klein-4b-txt2img-starter.api.json"
    ))
    .expect("FLUX.2 Klein text-to-image workflow JSON must be valid");
    let sdxl_img2img = json!({
        "1": {"class_type":"CheckpointLoaderSimple", "inputs":{"ckpt_name":"sd_xl_base_1.0.safetensors"}},
        "2": {"class_type":"CLIPTextEncode", "inputs":{"text":"", "clip":["1",1]}},
        "3": {"class_type":"CLIPTextEncode", "inputs":{"text":"", "clip":["1",1]}, "_meta":{"title":"Negative Prompt"}},
        "4": {"class_type":"LoadImage", "inputs":{"image":"input.png"}},
        "5": {"class_type":"VAEEncode", "inputs":{"pixels":["4",0], "vae":["1",2]}},
        "6": {"class_type":"KSampler", "inputs":{"model":["1",0], "positive":["2",0], "negative":["3",0], "latent_image":["5",0], "seed":123456789, "steps":20, "cfg":7.0, "sampler_name":"euler", "scheduler":"normal", "denoise":0.6}},
        "7": {"class_type":"VAEDecode", "inputs":{"samples":["6",0], "vae":["1",2]}},
        "8": {"class_type":"SaveImage", "inputs":{"images":["7",0], "filename_prefix":"CanvasBridge-Edit"}}
    });
    let sdxl_txt2img = json!({
        "1": {"class_type":"CheckpointLoaderSimple", "inputs":{"ckpt_name":"sd_xl_base_1.0.safetensors"}},
        "2": {"class_type":"CLIPTextEncode", "inputs":{"text":"", "clip":["1",1]}},
        "3": {"class_type":"CLIPTextEncode", "inputs":{"text":"", "clip":["1",1]}, "_meta":{"title":"Negative Prompt"}},
        "4": {"class_type":"EmptyLatentImage", "inputs":{"width":1024, "height":1024, "batch_size":1}},
        "5": {"class_type":"KSampler", "inputs":{"model":["1",0], "positive":["2",0], "negative":["3",0], "latent_image":["4",0], "seed":123456789, "steps":20, "cfg":7.0, "sampler_name":"euler", "scheduler":"normal", "denoise":1.0}},
        "6": {"class_type":"VAEDecode", "inputs":{"samples":["5",0], "vae":["1",2]}},
        "7": {"class_type":"SaveImage", "inputs":{"images":["6",0], "filename_prefix":"CanvasBridge-Create"}}
    });
    let flux_img2img = json!({
        "1": {"class_type":"UNETLoader", "inputs":{"unet_name":"flux1-dev.safetensors", "weight_dtype":"default"}},
        "2": {"class_type":"DualCLIPLoader", "inputs":{"clip_name1":"t5xxl_fp16.safetensors", "clip_name2":"clip_l.safetensors", "type":"flux"}},
        "3": {"class_type":"VAELoader", "inputs":{"vae_name":"ae.safetensors"}},
        "4": {"class_type":"CLIPTextEncode", "inputs":{"text":"", "clip":["2",0]}},
        "5": {"class_type":"CLIPTextEncode", "inputs":{"text":"", "clip":["2",0]}, "_meta":{"title":"Negative Prompt"}},
        "6": {"class_type":"LoadImage", "inputs":{"image":"input.png"}},
        "7": {"class_type":"VAEEncode", "inputs":{"pixels":["6",0], "vae":["3",0]}},
        "8": {"class_type":"KSampler", "inputs":{"model":["1",0], "positive":["4",0], "negative":["5",0], "latent_image":["7",0], "seed":123456789, "steps":20, "cfg":1.0, "sampler_name":"euler", "scheduler":"simple", "denoise":0.6}},
        "9": {"class_type":"VAEDecode", "inputs":{"samples":["8",0], "vae":["3",0]}},
        "10": {"class_type":"SaveImage", "inputs":{"images":["9",0], "filename_prefix":"CanvasBridge-FluxEdit"}}
    });
    vec![
        builtin_workflow(
            "builtin-flux2-klein-edit",
            "FLUX.2 Klein 4B 指令修图（中文）",
            "单张 PS 选区或画布输入的上下文指令修图，默认 4 步、CFG 1.0，并按输入图尺寸生成。",
            flux2_klein_edit,
        ),
        builtin_workflow(
            "builtin-flux2-klein-txt2img",
            "FLUX.2 Klein 4B 极速文生图（中文）",
            "FLUX.2 Klein 4B 中文文生图，默认 4 步、CFG 1.0，可覆盖画布宽高。",
            flux2_klein_txt2img,
        ),
        builtin_workflow(
            "builtin-sdxl-img2img",
            "PS 选区重绘（SDXL 图生图）",
            "将 Photoshop 选区作为输入图，使用本机 SDXL Checkpoint 重绘。",
            sdxl_img2img,
        ),
        builtin_workflow(
            "builtin-sdxl-txt2img",
            "灵感生成（SDXL 文生图）",
            "使用本机 SDXL Checkpoint 从提示词生成新图。",
            sdxl_txt2img,
        ),
        builtin_workflow(
            "builtin-flux-img2img",
            "Flux 图生图（分体模型）",
            "需要 Flux UNet、Dual CLIP 与 VAE 文件。",
            flux_img2img,
        ),
    ]
}

pub fn builtin_comfy_workflows() -> Vec<ComfyWorkflowItem> {
    builtin_comfy_workflow_templates()
        .into_iter()
        .take(4)
        .collect()
}

fn mapped_string(graph: &Map<String, Value>, target: &ComfyNodeFieldRef) -> Option<String> {
    graph
        .get(&target.node_id)
        .and_then(|node| node.get("inputs"))
        .and_then(|inputs| inputs.get(&target.field))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn catalog_missing_message(missing: &[String]) -> String {
    format!(
        "当前 ComfyUI 缺少该工作流所需的模型文件：{}。请切换为 SDXL 工作流或先安装对应模型。",
        missing.join("；")
    )
}

fn bind_workflow_models(
    graph: &mut Map<String, Value>,
    workflow: &ComfyWorkflowItem,
    requested_model: Option<&str>,
    catalog: &ComfyModelCatalog,
) -> Result<()> {
    let mut normalized_workflow = workflow.clone();
    backfill_comfy_workflow_mapping(&mut normalized_workflow);
    let mapping = &normalized_workflow.mapping;
    let requested_model = requested_model.map(str::trim).filter(|s| !s.is_empty());
    let mut loaders = mapping.model_loaders.clone();
    if loaders.is_empty() {
        for (model_type, reference) in [
            ("checkpoint", mapping.checkpoint.as_ref()),
            ("unet", mapping.unet.as_ref()),
            ("vae", mapping.vae.as_ref()),
            ("clip", mapping.clip1.as_ref()),
            ("clip", mapping.clip2.as_ref()),
        ] {
            if let Some(reference) = reference {
                loaders.push(ComfyModelLoaderRef {
                    node_id: reference.node_id.clone(),
                    class_type: String::new(),
                    field: reference.field.clone(),
                    model_type: model_type.to_string(),
                    model_name: mapped_string(graph, reference).unwrap_or_default(),
                });
            }
        }
    }
    let primary = mapping.primary_model.as_ref().or_else(|| {
        if mapping.primary_model_type.as_deref() == Some("unet") {
            mapping.unet.as_ref()
        } else {
            mapping.checkpoint.as_ref().or(mapping.unet.as_ref())
        }
    });
    let mut missing = Vec::new();
    if primary.is_none() && requested_model.is_some() {
        return Err(anyhow!(
            "当前工作流没有可绑定的 Checkpoint 或 UNET 模型节点。"
        ));
    }
    for loader in &loaders {
        let target = ComfyNodeFieldRef {
            node_id: loader.node_id.clone(),
            field: loader.field.clone(),
        };
        let original = mapped_string(graph, &target).unwrap_or_else(|| loader.model_name.clone());
        let is_primary = primary
            .map(|reference| reference.node_id == loader.node_id && reference.field == loader.field)
            .unwrap_or(false);
        match loader.model_type.as_str() {
            "checkpoint" | "unet" => {
                let (label, choices) = if loader.model_type == "checkpoint" {
                    ("Checkpoint", &catalog.checkpoints)
                } else {
                    ("UNET", &catalog.unets)
                };
                let candidate = if is_primary {
                    if let Some(override_name) = requested_model {
                        if !choices.iter().any(|name| name == override_name) {
                            return Err(anyhow!(
                                "当前 ComfyUI 未安装所选{}「{}」。",
                                label,
                                override_name
                            ));
                        }
                        Some(override_name.to_string())
                    } else if choices.iter().any(|name| name == &original) {
                        Some(original.clone())
                    } else if loader.model_type == "checkpoint" {
                        Some(choices.first().cloned().ok_or_else(|| {
                            anyhow!("当前 ComfyUI 没有安装可用 Checkpoint。请先在 ComfyUI 中安装 SDXL 模型。")
                        })?)
                    } else {
                        missing.push(format!("UNET ({})", original));
                        None
                    }
                } else if choices.iter().any(|name| name == &original) {
                    Some(original.clone())
                } else {
                    missing.push(format!("{} ({})", label, original));
                    None
                };
                if let Some(candidate) = candidate {
                    set_node_input(graph, &target, json!(candidate));
                }
            }
            "vae" => {
                if !catalog.vaes.iter().any(|installed| installed == &original) {
                    let entry = format!("VAE ({})", original);
                    if !missing.contains(&entry) {
                        missing.push(entry);
                    }
                }
            }
            "clip" => {
                if !catalog.clips.iter().any(|installed| installed == &original) {
                    let entry = format!("CLIP ({})", original);
                    if !missing.contains(&entry) {
                        missing.push(entry);
                    }
                }
            }
            _ => {}
        }
    }
    if !missing.is_empty() {
        return Err(anyhow!("{}", catalog_missing_message(&missing)));
    }
    Ok(())
}

/// 探测 ComfyUI 连通性并返回显存/队列摘要（同时服务于测试连接和顶部状态胶囊）
pub async fn fetch_comfyui_status(
    proxy_client: &Client,
    profile: &ProviderProfile,
) -> Result<ProviderBalance> {
    let base = normalize_comfy_base(&profile.base_url);
    let client = build_comfy_client(&base, Duration::from_secs(10), Some(proxy_client))?;
    let checked_at = Utc::now().to_rfc3339();

    let resp = comfy_get_response(&client, &base, &profile.api_key, "system_stats")
        .await
        .map_err(|e| {
            anyhow!(
                "无法连接 ComfyUI ({}): {}（请确认 ComfyUI 已启动）",
                base,
                e
            )
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "ComfyUI 接口异常 ({}): {}",
            status.as_u16(),
            extract_error_message(&text)
        ));
    }
    let stats: Value = serde_json::from_str(&text).with_context(|| {
        format!(
            "ComfyUI /system_stats 返回非 JSON: {}",
            truncate(&text, 160)
        )
    })?;

    let mut gpu_label = String::new();
    let mut vram_label = String::new();
    if let Some(dev) = stats
        .get("devices")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
    {
        if let Some(name) = dev.get("name").and_then(|v| v.as_str()) {
            // 精简类似 "cuda:0 NVIDIA GeForce RTX 4090 : cudaMallocAsync" 的冗长设备名
            let cleaned = name
                .split(':')
                .nth(1)
                .unwrap_or(name)
                .trim()
                .trim_start_matches("0 ")
                .replace("NVIDIA GeForce ", "")
                .replace("NVIDIA ", "")
                .trim()
                .to_string();
            gpu_label = truncate(&cleaned, 24);
        }
        let total = dev
            .get("vram_total")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let free = dev.get("vram_free").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if total > 0.0 {
            let gb = 1024.0 * 1024.0 * 1024.0;
            let used_gb = ((total - free).max(0.0)) / gb;
            let total_gb = total / gb;
            vram_label = format!("显存 {:.1}/{:.1}GB", used_gb, total_gb);
        }
    }

    // 顺带查一下队列深度（失败不影响主结果）
    let mut queue_label = String::new();
    if let Ok(qresp) = comfy_get_response(&client, &base, &profile.api_key, "queue").await {
        if qresp.status().is_success() {
            if let Ok(qj) = qresp.json::<Value>().await {
                let running = qj
                    .get("queue_running")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                let pending = qj
                    .get("queue_pending")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                if running + pending > 0 {
                    queue_label = format!("队列 {}", running + pending);
                }
            }
        }
    }

    let comfy_ver = stats
        .get("system")
        .and_then(|s| s.get("comfyui_version"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    // 胶囊空间有限且旁边已有 ComfyUI 图标与名称，summary 不再重复前缀，优先保证显存数字完整可见
    let summary = if !vram_label.is_empty() {
        vram_label.clone()
    } else if !gpu_label.is_empty() {
        format!("已连接 · {}", gpu_label)
    } else {
        "已连接".to_string()
    };

    let mut detail_parts = vec![format!("服务地址：{}", base)];
    if !comfy_ver.is_empty() {
        detail_parts.push(format!("版本：{}", comfy_ver));
    }
    if !gpu_label.is_empty() {
        detail_parts.push(format!("设备：{}", gpu_label));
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

/// 将 Gray8 蒙版 PNG 转为 RGBA PNG（R=G=B=gray, A=255-gray），兼容 LoadImageMask 默认 alpha（1-alpha 语义）及 RGB 各通道
fn gray_png_to_rgba_mask_png(bytes: &[u8]) -> Result<Vec<u8>> {
    let gray = image::load_from_memory(bytes)
        .map_err(|e| anyhow!("解析选区蒙版 PNG 失败: {}", e))?
        .to_luma8();
    let (width, height) = gray.dimensions();
    if width == 0 || height == 0 {
        return Err(anyhow!("选区蒙版尺寸为空"));
    }
    let rgba = image::RgbaImage::from_fn(width, height, |x, y| {
        let value = gray.get_pixel(x, y).0[0];
        // ComfyUI LoadImageMask(channel="alpha") 会取 1 - alpha，因此 alpha 取反；
        // 这样 alpha/red/green/blue 通道以及 ImageToMask 都会读成“选区=1.0”。
        image::Rgba([value, value, value, 255 - value])
    });
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    encoder
        .write_image(
            rgba.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| anyhow!("编码 RGBA 蒙版 PNG 失败: {}", e))?;
    Ok(out)
}

async fn upload_comfy_image(
    client: &Client,
    base: &str,
    api_key: &str,
    filename: &str,
    mime: &str,
    bytes: Vec<u8>,
) -> Result<String> {
    let safe_name = if filename.trim().is_empty() {
        format!("cb_{}.png", Uuid::new_v4().simple())
    } else {
        format!("cb_{}_{}", Uuid::new_v4().simple(), filename)
    };
    let make_form = || -> Result<Form> {
        let part = Part::bytes(bytes.clone())
            .file_name(safe_name.clone())
            .mime_str(if mime.is_empty() { "image/png" } else { mime })?;
        Ok(Form::new()
            .part("image", part)
            .text("type", "input")
            .text("overwrite", "true"))
    };
    let url = comfy_route_url(base, "upload/image", true);
    let response = attach_comfy_auth(client.post(&url).multipart(make_form()?), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "上传图片到 ComfyUI 失败: {}",
                describe_reqwest_error(&e, Some(&url))
            )
        })?;
    let resp = if response.status() == reqwest::StatusCode::NOT_FOUND {
        let legacy_url = comfy_route_url(base, "upload/image", false);
        attach_comfy_auth(client.post(&legacy_url).multipart(make_form()?), api_key)
            .send()
            .await
            .map_err(|e| {
                anyhow!(
                    "上传图片到 ComfyUI 失败: {}",
                    describe_reqwest_error(&e, Some(&legacy_url))
                )
            })?
    } else {
        response
    };
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "ComfyUI 上传图片失败 ({}): {}",
            status.as_u16(),
            extract_error_message(&text)
        ));
    }
    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("ComfyUI 上传图片响应非 JSON: {}", truncate(&text, 200)))?;
    let name = json
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("ComfyUI 上传响应缺少 name 字段: {}", truncate(&text, 200)))?;
    let subfolder = json
        .get("subfolder")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if subfolder.is_empty() {
        Ok(name.to_string())
    } else {
        Ok(format!("{}/{}", subfolder.trim_end_matches('/'), name))
    }
}

fn set_node_input(workflow: &mut Map<String, Value>, target: &ComfyNodeFieldRef, val: Value) {
    if let Some(inputs) = workflow
        .get_mut(&target.node_id)
        .and_then(|n| n.as_object_mut())
        .and_then(|n| n.get_mut("inputs"))
        .and_then(|i| i.as_object_mut())
    {
        inputs.insert(target.field.clone(), val);
    }
}

fn build_node_title_map(workflow: &Map<String, Value>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (id, val) in workflow {
        if let Some(obj) = val.as_object() {
            map.insert(id.clone(), node_title(obj, id));
        }
    }
    map
}

fn progress_node_title(
    data: &Value,
    node_titles: &HashMap<String, String>,
    current: &str,
) -> String {
    let node_id = data
        .get("node")
        .or_else(|| data.get("display_node"))
        .and_then(|node| {
            node.as_str()
                .map(str::to_string)
                .or_else(|| node.as_i64().map(|number| number.to_string()))
        });
    node_id
        .and_then(|id| node_titles.get(&id).cloned())
        .unwrap_or_else(|| current.to_string())
}

fn resolve_comfy_seed(base_seed: Option<i64>, idx: usize) -> u64 {
    match base_seed {
        Some(s) if s >= 0 => (s as u64).saturating_add(idx as u64),
        _ => {
            // 使用 UUID v4 生成高熵随机正整数种子（限制在 JS/ComfyUI 通用 53-bit 安全整数范围内）
            let raw = Uuid::new_v4().as_u128() as u64;
            raw & ((1u64 << 52) - 1)
        }
    }
}

fn allocate_dynamic_node_id(graph: &Map<String, Value>, next_id: &mut u64) -> String {
    loop {
        let candidate = next_id.to_string();
        *next_id = next_id.checked_add(1).unwrap_or(1);
        if !graph.contains_key(&candidate) {
            return candidate;
        }
    }
}

fn inject_reference_latent_chain(
    graph: &mut Map<String, Value>,
    sampler_id: &str,
    image_names: &[String],
) -> Result<()> {
    if image_names.is_empty() {
        return Ok(());
    }
    let context = detect_reference_latent_context(graph, sampler_id).ok_or_else(|| {
        anyhow!(
            "工作流无法建立多参考图链：需要 CFGGuider 正负向 ReferenceLatent 链和共用 VAEEncode"
        )
    })?;
    let mut positive_id = context.positive_id.clone();
    let mut negative_id = context.negative_id.clone();
    let mut next_id = graph
        .keys()
        .filter_map(|id| id.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        .saturating_add(1);

    for image_name in image_names {
        let load_id = allocate_dynamic_node_id(graph, &mut next_id);
        graph.insert(
            load_id.clone(),
            json!({"class_type": "LoadImage", "inputs": {"image": image_name}}),
        );

        let scale_id = allocate_dynamic_node_id(graph, &mut next_id);
        graph.insert(
            scale_id.clone(),
            json!({
                "class_type": "ImageScaleToTotalPixels",
                "inputs": {
                    "image": [load_id, 0],
                    "upscale_method": "nearest-exact",
                    "megapixels": 1,
                    "resolution_steps": 1
                }
            }),
        );

        let encode_id = allocate_dynamic_node_id(graph, &mut next_id);
        graph.insert(
            encode_id.clone(),
            json!({
                "class_type": "VAEEncode",
                "inputs": {"pixels": [scale_id, 0], "vae": context.vae_link.clone()}
            }),
        );

        let next_positive_id = allocate_dynamic_node_id(graph, &mut next_id);
        graph.insert(
            next_positive_id.clone(),
            json!({
                "class_type": "ReferenceLatent",
                "inputs": {"conditioning": [positive_id, 0], "latent": [encode_id, 0]}
            }),
        );
        let next_negative_id = allocate_dynamic_node_id(graph, &mut next_id);
        graph.insert(
            next_negative_id.clone(),
            json!({
                "class_type": "ReferenceLatent",
                "inputs": {"conditioning": [negative_id, 0], "latent": [encode_id, 0]}
            }),
        );
        positive_id = next_positive_id;
        negative_id = next_negative_id;
    }

    let guider_inputs = graph
        .get_mut(&context.guider_id)
        .and_then(Value::as_object_mut)
        .and_then(|node| node.get_mut("inputs"))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| anyhow!("工作流 CFGGuider 缺少 inputs"))?;
    guider_inputs.insert("positive".to_string(), json!([positive_id, 0]));
    guider_inputs.insert("negative".to_string(), json!([negative_id, 0]));
    Ok(())
}

fn patch_workflow_for_run(
    workflow: &ComfyWorkflowItem,
    req: &GenerateRequest,
    catalog: &ComfyModelCatalog,
    uploaded_input: Option<&str>,
    uploaded_ref: Option<&str>,
    uploaded_references: &[String],
    uploaded_mask: Option<&str>,
    run_idx: usize,
) -> Result<Map<String, Value>> {
    let mut graph = workflow
        .workflow_json
        .as_object()
        .cloned()
        .ok_or_else(|| anyhow!("工作流「{}」JSON 结构无效", workflow.name))?;

    let m = &workflow.mapping;

    bind_workflow_models(
        &mut graph,
        workflow,
        req.comfy_model_override.as_deref(),
        catalog,
    )?;

    if let Some(ref target) = m.positive_prompt {
        set_node_input(&mut graph, target, json!(req.prompt));
    }
    if let Some(ref target) = m.negative_prompt {
        if !req.negative_prompt.trim().is_empty() {
            set_node_input(&mut graph, target, json!(req.negative_prompt));
        }
    }
    if let (Some(ref target), Some(img_name)) = (&m.input_image, uploaded_input) {
        set_node_input(&mut graph, target, json!(img_name));
    }
    if let (Some(ref target), Some(ref_name)) = (&m.reference_image, uploaded_ref) {
        set_node_input(&mut graph, target, json!(ref_name));
    }
    if let (Some(ref target), Some(mask_name)) = (&m.mask_image, uploaded_mask) {
        set_node_input(&mut graph, target, json!(mask_name));
    }
    if m.supports_multi_reference && !uploaded_references.is_empty() {
        let summaries: Vec<_> = graph
            .iter()
            .filter_map(|(node_id, value)| {
                let node = value.as_object()?;
                let class_type = node.get("class_type").and_then(Value::as_str)?;
                Some(ComfyWorkflowNodeSummary {
                    node_id: node_id.clone(),
                    class_type: class_type.to_string(),
                    title: node_title(node, node_id),
                    fields: Vec::new(),
                    is_output: is_output_class(class_type),
                })
            })
            .collect();
        let sampler_id = output_connected_primary_sampler(&graph, &summaries)
            .filter(|sampler_id| detect_reference_latent_context(&graph, sampler_id).is_some())
            .ok_or_else(|| anyhow!("工作流无法建立多参考图链：找不到主采样器连接的 CFGGuider"))?;
        inject_reference_latent_chain(&mut graph, &sampler_id, uploaded_references)?;
    }
    if let Some(ref target) = m.seed {
        let seed_val = resolve_comfy_seed(req.sd_seed, run_idx);
        set_node_input(&mut graph, target, json!(seed_val));
    }
    if let (Some(ref target), Some(steps)) = (&m.steps, req.steps) {
        set_node_input(&mut graph, target, json!(steps.clamp(1, 150)));
    }
    if let (Some(ref target), Some(cfg)) = (&m.cfg, req.cfg_scale) {
        set_node_input(&mut graph, target, json!(cfg.clamp(0.0, 30.0)));
    }
    if let (Some(ref target), Some(denoise)) = (&m.denoise, req.denoising_strength) {
        set_node_input(&mut graph, target, json!(denoise.clamp(0.01, 1.0)));
    }

    // 仅在非图生图（未上传输入图）且映射了尺寸节点时，按工作台比例/清晰度覆盖宽高
    if uploaded_input.is_none() {
        if let (Some(ref w_ref), Some(ref h_ref)) = (&m.width, &m.height) {
            if let Some(size_str) = compute_size_for_aspect(&req.aspect_ratio, &req.resolution_tier)
            {
                let mut parts = size_str.split('x');
                if let (Some(ws), Some(hs)) = (parts.next(), parts.next()) {
                    if let (Ok(w), Ok(h)) = (ws.parse::<u32>(), hs.parse::<u32>()) {
                        let w8 = (w.clamp(256, 4096) / 8).max(32) * 8;
                        let h8 = (h.clamp(256, 4096) / 8).max(32) * 8;
                        set_node_input(&mut graph, w_ref, json!(w8));
                        set_node_input(&mut graph, h_ref, json!(h8));
                    }
                }
            }
        }
    }

    Ok(graph)
}

async fn submit_comfy_prompt(
    client: &Client,
    base: &str,
    api_key: &str,
    client_id: &str,
    prompt_graph: &Map<String, Value>,
) -> Result<String> {
    let payload = json!({
        "prompt": prompt_graph,
        "client_id": client_id,
    });
    let resp = comfy_post_json_response(client, base, api_key, "prompt", &payload)
        .await
        .map_err(|e| anyhow!("提交 ComfyUI 工作流失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "ComfyUI 拒绝工作流 ({}): {}",
            status.as_u16(),
            format_comfy_submit_error(&text)
        ));
    }
    let json: Value = serde_json::from_str(&text)
        .with_context(|| format!("ComfyUI /prompt 返回非 JSON: {}", truncate(&text, 220)))?;
    if let Some(node_errs) = json
        .get("node_errors")
        .and_then(|v| v.as_object())
        .filter(|m| !m.is_empty())
    {
        return Err(anyhow!(
            "ComfyUI 工作流校验失败：{}",
            format_node_errors(&Value::Object(node_errs.clone()))
        ));
    }
    json.get("prompt_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| {
            anyhow!(
                "ComfyUI /prompt 响应缺少 prompt_id: {}",
                truncate(&text, 220)
            )
        })
}

fn format_comfy_submit_error(text: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        let base_msg = v
            .get("error")
            .and_then(|e| e.get("message").or_else(|| e.get("details")))
            .and_then(|m| m.as_str())
            .unwrap_or("");
        if v.get("node_errors").and_then(Value::as_object).is_some() {
            return format_node_errors(v.get("node_errors").unwrap_or(&Value::Null));
        }
        if !base_msg.is_empty() {
            return truncate(base_msg, 280);
        }
    }
    extract_error_message(text)
}

fn format_validation_detail(error: &Value) -> String {
    let detail = error
        .get("details")
        .or_else(|| error.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("参数校验失败");
    let lower = detail.to_ascii_lowercase();
    if lower.contains("value not in list") || lower.contains("not in [") {
        let parameter_detail = detail
            .strip_prefix("Value not in list:")
            .or_else(|| detail.strip_prefix("Value not in list"))
            .unwrap_or(detail)
            .trim();
        let field = error
            .get("extra_info")
            .and_then(|v| v.get("input_name"))
            .and_then(Value::as_str)
            .or_else(|| {
                parameter_detail
                    .split_once(':')
                    .map(|(name, _)| name.trim())
            })
            .unwrap_or("模型或参数");
        let value = parameter_detail
            .split_once(':')
            .map(|(_, rest)| rest.trim())
            .unwrap_or(parameter_detail);
        return format!(
            "参数「{}」引用的值 {} 未在本机 ComfyUI 安装或可选项列表中",
            field,
            truncate(value, 120)
        );
    }
    if lower.contains("required input") || lower.contains("missing required input") {
        return format!("工作流缺少必填参数：{}", truncate(detail, 160));
    }
    truncate(detail, 180)
}

fn format_node_errors(node_errors: &Value) -> String {
    let Some(nodes) = node_errors.as_object() else {
        return "节点参数校验失败，请检查工作流节点设置。".to_string();
    };
    let mut details = Vec::new();
    for (node_id, info) in nodes.iter().take(4) {
        let class_name = info
            .get("class_type")
            .and_then(Value::as_str)
            .unwrap_or("未知节点");
        let errors = info.get("errors").and_then(Value::as_array);
        if let Some(errors) = errors {
            for error in errors.iter().take(2) {
                details.push(format!(
                    "节点 #{}（{}）：{}",
                    node_id,
                    class_name,
                    format_validation_detail(error)
                ));
            }
        } else {
            details.push(format!("节点 #{}（{}）参数校验失败", node_id, class_name));
        }
    }
    if details.is_empty() {
        "节点参数校验失败，请检查工作流节点设置。".to_string()
    } else {
        details.join("；")
    }
}

async fn fetch_comfy_history_outputs(
    client: &Client,
    base: &str,
    api_key: &str,
    prompt_id: &str,
    preferred_output_node: Option<&str>,
) -> Result<Option<Vec<(String, String, String)>>> {
    let resp = comfy_get_response(client, base, api_key, &format!("history/{}", prompt_id))
        .await
        .map_err(|e| anyhow!("查询 ComfyUI 历史失败: {}", e))?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let json: Value = match resp.json().await {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let Some(entry) = json.get(prompt_id).and_then(|v| v.as_object()) else {
        return Ok(None);
    };
    if let Some(status) = entry.get("status").and_then(|v| v.as_object()) {
        if status
            .get("status_str")
            .and_then(|s| s.as_str())
            .map(|s| s.eq_ignore_ascii_case("error"))
            .unwrap_or(false)
        {
            return Err(anyhow!("ComfyUI 执行出错，请查看 ComfyUI 控制台日志"));
        }
    }
    let Some(outputs) = entry.get("outputs").and_then(|v| v.as_object()) else {
        return Ok(None);
    };

    let collect_from = |node_val: &Value, out: &mut Vec<(String, String, String)>| {
        if let Some(images) = node_val.get("images").and_then(|v| v.as_array()) {
            for img in images {
                if let Some(fname) = img.get("filename").and_then(|v| v.as_str()) {
                    let subfolder = img
                        .get("subfolder")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let img_type = img
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("output")
                        .to_string();
                    out.push((fname.to_string(), subfolder, img_type));
                }
            }
        }
    };

    let mut collected = Vec::new();
    if let Some(pref_id) = preferred_output_node.filter(|s| !s.trim().is_empty()) {
        if let Some(node_val) = outputs.get(pref_id) {
            collect_from(node_val, &mut collected);
        }
    }
    if collected.is_empty() {
        // 先收正式 output 类型，没有再收 preview/temp
        let mut temp_fallback = Vec::new();
        for (_nid, node_val) in outputs {
            let mut tmp = Vec::new();
            collect_from(node_val, &mut tmp);
            for item in tmp {
                if item.2 == "output" {
                    collected.push(item);
                } else {
                    temp_fallback.push(item);
                }
            }
        }
        if collected.is_empty() {
            collected = temp_fallback;
        }
    }

    Ok(Some(collected))
}

async fn download_comfy_view_image(
    client: &Client,
    base: &str,
    api_key: &str,
    filename: &str,
    subfolder: &str,
    img_type: &str,
) -> Result<DecodedImage> {
    let mut endpoint = reqwest::Url::parse(&comfy_route_url(base, "view", true))?;
    endpoint
        .query_pairs_mut()
        .append_pair("filename", filename)
        .append_pair("subfolder", subfolder)
        .append_pair("type", img_type);
    let response = attach_comfy_auth(client.get(endpoint.clone()), api_key)
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "下载 ComfyUI 结果图失败: {}",
                describe_reqwest_error(&e, None)
            )
        })?;
    let resp = if response.status() == reqwest::StatusCode::NOT_FOUND {
        let mut legacy = reqwest::Url::parse(&comfy_route_url(base, "view", false))?;
        legacy
            .query_pairs_mut()
            .append_pair("filename", filename)
            .append_pair("subfolder", subfolder)
            .append_pair("type", img_type);
        attach_comfy_auth(client.get(legacy), api_key)
            .send()
            .await
            .map_err(|e| {
                anyhow!(
                    "下载 ComfyUI 结果图失败: {}",
                    describe_reqwest_error(&e, None)
                )
            })?
    } else {
        response
    };
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "下载 ComfyUI 结果图失败 ({}): {}",
            status.as_u16(),
            truncate(&text, 180)
        ));
    }
    let raw = resp.bytes().await?.to_vec();
    normalize_to_png_async(raw).await
}

type ComfyWsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect_comfy_ws(base: &str, api_key: &str, client_id: &str) -> Option<ComfyWsStream> {
    let ws_url = build_comfy_ws_url(base, client_id).ok()?;
    let mut ws_req = ws_url.into_client_request().ok()?;
    if let Some(auth_val) = build_auth_header_value(api_key) {
        if let Ok(hv) = HeaderValue::from_str(&auth_val) {
            ws_req.headers_mut().insert(AUTHORIZATION, hv);
        }
    }
    match tokio::time::timeout(
        Duration::from_secs(4),
        tokio_tungstenite::connect_async(ws_req),
    )
    .await
    {
        Ok(Ok((ws_stream, _))) => Some(ws_stream),
        _ => None,
    }
}

async fn wait_for_comfy_completion(
    client: &Client,
    base: &str,
    api_key: &str,
    prompt_id: &str,
    node_titles: &HashMap<String, String>,
    prefix: &str,
    mut ws_opt: Option<ComfyWsStream>,
    on_progress: Option<&ProgressCallback>,
) -> Result<()> {
    let deadline = Instant::now() + COMFY_TIMEOUT_RUN;
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    let emit = |msg: String, last_emit: &mut Instant, force: bool| {
        if let Some(cb) = on_progress {
            if force || last_emit.elapsed() >= Duration::from_millis(150) {
                *last_emit = Instant::now();
                cb(msg);
            }
        }
    };

    if let Some(ref mut ws_stream) = ws_opt {
        let mut current_node_name = String::new();
        while Instant::now() < deadline {
            let next_msg = tokio::time::timeout(Duration::from_secs(3), ws_stream.next()).await;
            match next_msg {
                Ok(Some(Ok(Message::Text(text)))) => {
                    let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else {
                        continue;
                    };
                    let msg_type = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    let data = v.get("data").unwrap_or(&Value::Null);
                    let msg_pid = data.get("prompt_id").and_then(|s| s.as_str());
                    if let Some(pid) = msg_pid {
                        if pid != prompt_id {
                            continue;
                        }
                    }
                    match msg_type {
                        "execution_start" => {
                            emit(format!("{}ComfyUI 开始执行…", prefix), &mut last_emit, true);
                        }
                        "executing" => {
                            let node_opt = data.get("node").and_then(|n| n.as_str());
                            if let Some(nid) = node_opt {
                                current_node_name = node_titles
                                    .get(nid)
                                    .cloned()
                                    .unwrap_or_else(|| format!("节点 #{}", nid));
                                emit(
                                    format!("{}执行：{}", prefix, current_node_name),
                                    &mut last_emit,
                                    true,
                                );
                            } else if msg_pid == Some(prompt_id) {
                                // ComfyUI 协议约定：executing 且 node == null 表示该 prompt_id 执行完毕
                                return Ok(());
                            }
                        }
                        "progress" => {
                            current_node_name =
                                progress_node_title(data, node_titles, &current_node_name);
                            let value = data.get("value").and_then(|n| n.as_u64()).unwrap_or(0);
                            let max = data.get("max").and_then(|n| n.as_u64()).unwrap_or(0);
                            if max > 0 {
                                let pct = ((value as f64 / max as f64) * 100.0).round() as u64;
                                let label = if current_node_name.is_empty() {
                                    format!("{}采样中 {}/{} ({}%)", prefix, value, max, pct)
                                } else {
                                    format!(
                                        "{}{} {}/{} ({}%)",
                                        prefix, current_node_name, value, max, pct
                                    )
                                };
                                emit(label, &mut last_emit, value >= max);
                            }
                        }
                        "execution_error" => {
                            let node_type = data
                                .get("node_type")
                                .and_then(|s| s.as_str())
                                .unwrap_or("未知节点");
                            let exc_type = data
                                .get("exception_type")
                                .and_then(|s| s.as_str())
                                .unwrap_or("Error");
                            let exc_msg = data
                                .get("exception_message")
                                .and_then(|s| s.as_str())
                                .unwrap_or("执行失败");
                            return Err(anyhow!(
                                "ComfyUI 节点 {} 执行报错 ({}): {}",
                                node_type,
                                exc_type,
                                truncate(exc_msg.trim(), 240)
                            ));
                        }
                        "execution_interrupted" => {
                            return Err(anyhow!("ComfyUI 任务已被中断"));
                        }
                        _ => {}
                    }
                }
                Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => {
                    // WS 断开时落入下方 HTTP 轮询检查是否已完成
                    break;
                }
                Ok(Some(Ok(_))) => {}
                Err(_) => {
                    // 空闲心跳窗口顺手查一次 history，避免错过已秒完的缓存任务
                    if let Ok(Some(_)) =
                        fetch_comfy_history_outputs(client, base, api_key, prompt_id, None).await
                    {
                        return Ok(());
                    }
                }
            }
        }
    }

    // HTTP /history 轮询兜底
    while Instant::now() < deadline {
        if let Some(_) = fetch_comfy_history_outputs(client, base, api_key, prompt_id, None).await?
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(650)).await;
    }

    Err(anyhow!("ComfyUI 执行超时（超过 10 分钟未返回结果）"))
}

fn queue_contains_running_prompt(queue: &Value, prompt_id: &str) -> bool {
    queue
        .get("queue_running")
        .and_then(|v| v.as_array())
        .map(|items| {
            items.iter().any(|item| {
                item.get(1)
                    .and_then(|id| id.as_str())
                    .map(|id| id == prompt_id)
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

/// 取消任务时向 ComfyUI 发送移出队列请求；仅在确认 prompt 正在运行时才发送全局 /interrupt
pub async fn interrupt_comfyui_run(
    base_url: &str,
    api_key: &str,
    prompt_id: &str,
    proxy_client: Option<Client>,
) {
    let base = normalize_comfy_base(base_url);
    let Ok(client) = build_comfy_client(&base, Duration::from_secs(5), proxy_client.as_ref())
    else {
        return;
    };
    // 先查询队列：只有 /queue 成功且明确确认 prompt 正在执行时才发送全局 /interrupt；
    // 仅在排队中或查询失败时只移出队列，避免误中断其他正在运行的任务。
    let confirmed_running =
        if let Ok(qresp) = comfy_get_response(&client, &base, api_key, "queue").await {
            if qresp.status().is_success() {
                qresp
                    .json::<Value>()
                    .await
                    .map(|qjson| queue_contains_running_prompt(&qjson, prompt_id))
                    .unwrap_or(false)
            } else {
                false
            }
        } else {
            false
        };

    // 无论排队中还是运行中都先从队列移除该 prompt
    let _ = comfy_post_json_response(
        &client,
        &base,
        api_key,
        "queue",
        &json!({ "delete": [prompt_id] }),
    )
    .await;

    // 仅在明确确认位于 queue_running 时触发全局 /interrupt
    if confirmed_running {
        let _ = comfy_post_empty_response(&client, &base, api_key, "interrupt").await;
    }
}

/// 执行本地/远程 ComfyUI 工作流生成（零侵入、实时 WS 进度、支持中断）
pub async fn generate_comfyui(
    proxy_client: &Client,
    proxy_active: bool,
    profile: &ProviderProfile,
    workflow: &ComfyWorkflowItem,
    req: &GenerateRequest,
    primary_image: Option<(String, String, Vec<u8>)>,
    reference_images: Vec<(String, String, Vec<u8>)>,
    mask_png: Option<Vec<u8>>,
    on_progress: Option<ProgressCallback>,
    on_submitted: Option<PromptSubmittedCallback>,
) -> Result<Vec<DecodedImage>> {
    require_primary_image(&workflow.mapping, primary_image.as_ref(), &reference_images)?;
    let base = normalize_comfy_base(&profile.base_url);
    let client = build_comfy_client(&base, COMFY_TIMEOUT_HTTP, Some(proxy_client))?;
    let catalog = fetch_comfy_catalog(proxy_client, profile).await?;
    // 提交前校验工作流模型依赖，避免先上传素材再因模型不匹配而失败。
    let mut preflight_graph = workflow
        .workflow_json
        .as_object()
        .cloned()
        .ok_or_else(|| anyhow!("工作流「{}」JSON 结构无效", workflow.name))?;
    bind_workflow_models(
        &mut preflight_graph,
        workflow,
        req.comfy_model_override.as_deref(),
        &catalog,
    )?;

    if let Some(ref cb) = on_progress {
        cb(format!("正在上传素材到 ComfyUI（{}）…", workflow.name));
    }

    // 先绑定主图，再上传静态映射的第 1 张参考图和动态链的后续参考图。
    let mut uploaded_input: Option<String> = None;
    let mut uploaded_ref: Option<String> = None;
    let mut uploaded_references: Vec<String> = Vec::new();

    if let Some((fname, mime, bytes)) =
        primary_image.filter(|_| workflow.mapping.input_image.is_some())
    {
        uploaded_input =
            Some(upload_comfy_image(&client, &base, &profile.api_key, &fname, &mime, bytes).await?);
    }
    if !reference_images.is_empty()
        && workflow.mapping.reference_image.is_none()
        && !workflow.mapping.supports_multi_reference
    {
        if let Some(ref cb) = on_progress {
            cb("当前工作流不支持参考图，已忽略工作台参考图".to_string());
        }
    } else if reference_images.len() > 1
        && workflow.mapping.reference_image.is_some()
        && !workflow.mapping.supports_multi_reference
    {
        if let Some(ref cb) = on_progress {
            cb("当前工作流只映射一张参考图，已忽略第 2 张及之后的参考图".to_string());
        }
    }
    for (index, (fname, mime, bytes)) in reference_images.into_iter().enumerate() {
        let bind_static = index == 0 && workflow.mapping.reference_image.is_some();
        let append_dynamic = workflow.mapping.supports_multi_reference && !bind_static;
        if !bind_static && !append_dynamic {
            continue;
        }
        let uploaded =
            upload_comfy_image(&client, &base, &profile.api_key, &fname, &mime, bytes).await?;
        if bind_static {
            uploaded_ref = Some(uploaded);
        } else {
            uploaded_references.push(uploaded);
        }
    }

    let mut uploaded_mask: Option<String> = None;
    if workflow.mapping.mask_image.is_some() {
        if let Some(mask_bytes) = mask_png {
            let rgba_mask = gray_png_to_rgba_mask_png(&mask_bytes)?;
            uploaded_mask = Some(
                upload_comfy_image(
                    &client,
                    &base,
                    &profile.api_key,
                    "mask.png",
                    "image/png",
                    rgba_mask,
                )
                .await?,
            );
        }
    }

    let count = req.count.clamp(1, 4) as usize;
    let mut results: Vec<DecodedImage> = Vec::with_capacity(count);

    for run_idx in 0..count {
        let prefix = if count > 1 {
            format!("[{}/{}] ", run_idx + 1, count)
        } else {
            String::new()
        };
        let patched = patch_workflow_for_run(
            workflow,
            req,
            &catalog,
            uploaded_input.as_deref(),
            uploaded_ref.as_deref(),
            &uploaded_references,
            uploaded_mask.as_deref(),
            run_idx,
        )?;
        let node_titles = build_node_title_map(&patched);
        let client_id = Uuid::new_v4().to_string();

        if let Some(ref cb) = on_progress {
            cb(format!("{}已提交 ComfyUI：{}", prefix, workflow.name));
        }

        // 先建立 WS 监听再提交 /prompt，确保极快模型（如 4 步 Turbo/Lightning）也能捕获第 1 步进度；
        // 若 WS 建连失败（例如反代禁用 WS），wait_for_comfy_completion 会自动回退 HTTP /history 轮询。
        // 公网主机且代理生效时跳过原始 WS 建连（避免绕过代理泄露鉴权头），改走代理感知的 HTTP 轮询。
        let ws_opt = if can_use_raw_comfy_ws(&base, proxy_active) {
            connect_comfy_ws(&base, &profile.api_key, &client_id).await
        } else {
            None
        };
        let prompt_id =
            submit_comfy_prompt(&client, &base, &profile.api_key, &client_id, &patched).await?;

        if let Some(ref sub_cb) = on_submitted {
            sub_cb(base.clone(), profile.api_key.clone(), prompt_id.clone());
        }

        wait_for_comfy_completion(
            &client,
            &base,
            &profile.api_key,
            &prompt_id,
            &node_titles,
            &prefix,
            ws_opt,
            on_progress.as_ref(),
        )
        .await?;

        let outputs = fetch_comfy_history_outputs(
            &client,
            &base,
            &profile.api_key,
            &prompt_id,
            workflow.mapping.output_node_id.as_deref(),
        )
        .await?
        .unwrap_or_default();

        if outputs.is_empty() {
            return Err(anyhow!(
                "ComfyUI 工作流执行完成但未产生输出图片，请确认工作流包含 SaveImage 或 PreviewImage 节点"
            ));
        }

        // 若单次工作流输出多张图，按需收满 count；常规情况取首张或全部
        for (fname, subfolder, img_type) in outputs {
            if results.len() >= count {
                break;
            }
            let dec = download_comfy_view_image(
                &client,
                &base,
                &profile.api_key,
                &fname,
                &subfolder,
                &img_type,
            )
            .await?;
            results.push(dec);
        }
        if results.len() >= count {
            break;
        }
    }

    if results.is_empty() {
        return Err(anyhow!("ComfyUI 未返回任何可用图片"));
    }

    Ok(results)
}

fn require_primary_image(
    mapping: &ComfyWorkflowMapping,
    primary_image: Option<&(String, String, Vec<u8>)>,
    reference_images: &[(String, String, Vec<u8>)],
) -> Result<()> {
    if (mapping.input_image.is_some() || mapping.supports_multi_reference)
        && primary_image.is_none()
    {
        if !reference_images.is_empty() {
            return Err(anyhow!(
                "请先捕获 Photoshop 选区作为主图（图1），参考图将作为图2参与合成"
            ));
        }
        return Err(anyhow!(
            "当前工作流需要输入图像（图生图 / 指令修图），请先在 Photoshop 中捕获选区，或切换为文生图工作流"
        ));
    }
    if mapping.reference_image.is_some() && reference_images.is_empty() {
        return Err(anyhow!(
            "当前工作流包含静态参考图节点（图2），请先在工作台添加参考图后再生成"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod comfyui_tests {
    use super::*;

    fn test_generate_request() -> GenerateRequest {
        serde_json::from_value(json!({
            "profileId": "test-profile",
            "model": "FLUX.2 Klein 4B",
            "prompt": "中文电影级人像",
            "aspectRatio": "1:1",
            "size": "1024x1024",
            "resolutionTier": "1K",
            "count": 1,
            "autoPlace": false,
            "fitMode": "contain",
            "steps": 9,
            "cfgScale": 1.2,
            "sdSeed": 42
        }))
        .unwrap()
    }

    fn klein_catalog() -> ComfyModelCatalog {
        ComfyModelCatalog {
            unets: vec!["flux-2-klein-4b-fp8.safetensors".into()],
            clips: vec!["qwen_3_4b.safetensors".into()],
            vaes: vec!["flux2-vae.safetensors".into()],
            ..Default::default()
        }
    }

    #[test]
    fn image_workflow_requires_a_real_primary_image_before_submission() {
        let mapping = ComfyWorkflowMapping {
            input_image: Some(ComfyNodeFieldRef {
                node_id: "4".into(),
                field: "image".into(),
            }),
            ..Default::default()
        };
        let reference_only = vec![("ref.png".into(), "image/png".into(), vec![1])];
        let error = require_primary_image(&mapping, None, &reference_only).unwrap_err();
        assert_eq!(
            error.to_string(),
            "请先捕获 Photoshop 选区作为主图（图1），参考图将作为图2参与合成"
        );

        let text_to_image = ComfyWorkflowMapping::default();
        assert!(require_primary_image(&text_to_image, None, &reference_only).is_ok());
        let primary_image = ("canvas.png".into(), "image/png".into(), vec![1]);
        assert!(require_primary_image(&mapping, Some(&primary_image), &reference_only).is_ok());
    }

    #[test]
    fn multi_sampler_mapping_stays_on_the_output_connected_sampler_chain() {
        let mut graph: Value = serde_json::from_str(include_str!(
            "../../../workflows/flux2-klein-4b-edit-starter.api.json"
        ))
        .unwrap();
        let nodes = graph.as_object_mut().unwrap();
        nodes.insert(
            "0".into(),
            json!({
                "class_type":"KSampler",
                "inputs":{
                    "model":["20",0], "positive":["21",0], "latent_image":["24",0],
                    "seed":987, "steps":28, "cfg":8.0, "sampler_name":"dpmpp_2m", "denoise":0.4
                }
            }),
        );
        nodes.insert(
            "20".into(),
            json!({"class_type":"UNETLoader","inputs":{"unet_name":"stage-one.safetensors","weight_dtype":"default"}}),
        );
        nodes.insert(
            "21".into(),
            json!({"class_type":"CLIPTextEncode","inputs":{"text":"unconnected stage one prompt","clip":["2",0]}}),
        );
        nodes.insert(
            "23".into(),
            json!({"class_type":"LoadImage","inputs":{"image":"stage-one.png"}}),
        );
        nodes.insert(
            "24".into(),
            json!({"class_type":"VAEEncode","inputs":{"pixels":["23",0],"vae":["25",0]}}),
        );
        nodes.insert(
            "25".into(),
            json!({"class_type":"VAELoader","inputs":{"vae_name":"stage-one-vae.safetensors"}}),
        );
        nodes
            .get_mut("17")
            .and_then(|node| node.get_mut("inputs"))
            .and_then(Value::as_object_mut)
            .unwrap()
            .insert("latent_image".into(), json!(["0", 0]));

        let inspected = inspect_workflow_json(&graph.to_string(), None).unwrap();
        let mapping = inspected.detected_mapping;
        assert_eq!(
            mapping.sampler.as_ref().map(|field| field.node_id.as_str()),
            Some("15")
        );
        assert_eq!(
            mapping.steps.as_ref().map(|field| field.node_id.as_str()),
            Some("13")
        );
        assert_eq!(
            mapping.cfg.as_ref().map(|field| field.node_id.as_str()),
            Some("14")
        );
        assert_eq!(
            mapping.seed.as_ref().map(|field| field.node_id.as_str()),
            Some("16")
        );
        assert_eq!(
            mapping
                .positive_prompt
                .as_ref()
                .map(|field| field.node_id.as_str()),
            Some("8")
        );
        assert_eq!(
            mapping
                .input_image
                .as_ref()
                .map(|field| field.node_id.as_str()),
            Some("4")
        );
        assert_eq!(
            mapping
                .primary_model
                .as_ref()
                .map(|field| field.node_id.as_str()),
            Some("1")
        );
        assert!(mapping.denoise.is_none());
    }

    #[test]
    fn flux2_klein_edit_template_sniffs_sampler_guider_prompt_and_single_image_chain() {
        let graph: Value = serde_json::from_str(include_str!(
            "../../../workflows/flux2-klein-4b-edit-starter.api.json"
        ))
        .unwrap();
        let inspected = inspect_workflow_json(&graph.to_string(), None).unwrap();
        let mapping = inspected.detected_mapping;

        assert_eq!(mapping.primary_model_type.as_deref(), Some("unet"));
        assert_eq!(
            mapping
                .primary_model
                .as_ref()
                .map(|field| field.node_id.as_str()),
            Some("1")
        );
        assert_eq!(
            mapping
                .positive_prompt
                .as_ref()
                .map(|field| field.node_id.as_str()),
            Some("8")
        );
        assert!(mapping.negative_prompt.is_none());
        assert_eq!(
            mapping
                .input_image
                .as_ref()
                .map(|field| field.node_id.as_str()),
            Some("4")
        );
        assert!(mapping.reference_image.is_none());
        assert!(mapping.supports_multi_reference);
        let primary_image = ("primary.png".into(), "image/png".into(), vec![1]);
        assert!(require_primary_image(&mapping, Some(&primary_image), &[]).is_ok());
        assert_eq!(
            mapping
                .steps
                .as_ref()
                .map(|field| (field.node_id.as_str(), field.field.as_str())),
            Some(("13", "steps"))
        );
        assert_eq!(
            mapping
                .cfg
                .as_ref()
                .map(|field| (field.node_id.as_str(), field.field.as_str())),
            Some(("14", "cfg"))
        );
        assert_eq!(
            mapping
                .seed
                .as_ref()
                .map(|field| (field.node_id.as_str(), field.field.as_str())),
            Some(("16", "noise_seed"))
        );
        assert!(mapping.width.is_none() && mapping.height.is_none());
        assert!(mapping.denoise.is_none());
        assert_eq!(mapping.model_loaders.len(), 3);
    }

    #[test]
    fn flux2_klein_dynamic_reference_chain_preserves_primary_dimensions_and_guider_tails() {
        let graph: Value = serde_json::from_str(include_str!(
            "../../../workflows/flux2-klein-4b-edit-starter.api.json"
        ))
        .unwrap();
        let inspected = inspect_workflow_json(&graph.to_string(), None).unwrap();
        assert!(inspected.detected_mapping.supports_multi_reference);
        let workflow = ComfyWorkflowItem {
            id: "klein-edit".into(),
            name: "FLUX.2 Klein 4B 指令修图（中文）".into(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: inspected.normalized_json,
            mapping: inspected.detected_mapping,
        };

        for (references, expected_nodes) in [
            (vec!["ref-one.png".to_string()], 5usize),
            (
                vec!["ref-one.png".to_string(), "ref-two.png".to_string()],
                10usize,
            ),
        ] {
            let patched = patch_workflow_for_run(
                &workflow,
                &test_generate_request(),
                &klein_catalog(),
                Some("primary.png"),
                None,
                &references,
                None,
                0,
            )
            .unwrap();
            assert_eq!(
                patched.len(),
                workflow.workflow_json.as_object().unwrap().len() + expected_nodes
            );
            assert_eq!(patched["4"]["inputs"]["image"], "primary.png");
            assert_eq!(patched["5"]["inputs"]["image"], json!(["4", 0]));
            assert_eq!(patched["6"]["inputs"]["image"], json!(["5", 0]));

            let ids: HashSet<_> = patched.keys().collect();
            assert_eq!(ids.len(), patched.len());
            let new_loads: Vec<_> = patched
                .iter()
                .filter(|(id, node)| {
                    !workflow
                        .workflow_json
                        .as_object()
                        .unwrap()
                        .contains_key(*id)
                        && node["class_type"] == "LoadImage"
                })
                .collect();
            assert_eq!(new_loads.len(), references.len());
            let mut positive_tail = "10".to_string();
            let mut negative_tail = "11".to_string();
            for (index, (id, node)) in new_loads.iter().enumerate() {
                assert_eq!(node["inputs"]["image"], references[index]);
                let (scale_id, scale) = patched
                    .iter()
                    .find(|(_, candidate)| {
                        candidate["class_type"] == "ImageScaleToTotalPixels"
                            && candidate["inputs"]["image"][0].as_str() == Some(id.as_str())
                    })
                    .unwrap();
                assert_eq!(scale["inputs"]["upscale_method"], "nearest-exact");
                let (encode_id, _) = patched
                    .iter()
                    .find(|(_, candidate)| {
                        candidate["class_type"] == "VAEEncode"
                            && candidate["inputs"]["pixels"][0].as_str() == Some(scale_id)
                    })
                    .unwrap();
                assert_eq!(patched[encode_id]["inputs"]["vae"], json!(["3", 0]));

                let next_positive = patched
                    .iter()
                    .find(|(_, candidate)| {
                        candidate["class_type"] == "ReferenceLatent"
                            && candidate["inputs"]["conditioning"][0].as_str()
                                == Some(positive_tail.as_str())
                            && candidate["inputs"]["latent"][0].as_str() == Some(encode_id.as_str())
                    })
                    .map(|(node_id, _)| node_id.clone())
                    .unwrap();
                let next_negative = patched
                    .iter()
                    .find(|(_, candidate)| {
                        candidate["class_type"] == "ReferenceLatent"
                            && candidate["inputs"]["conditioning"][0].as_str()
                                == Some(negative_tail.as_str())
                            && candidate["inputs"]["latent"][0].as_str() == Some(encode_id.as_str())
                    })
                    .map(|(node_id, _)| node_id.clone())
                    .unwrap();
                positive_tail = next_positive;
                negative_tail = next_negative;
            }
            assert_eq!(patched["14"]["inputs"]["positive"][0], positive_tail);
            assert_eq!(patched["14"]["inputs"]["negative"][0], negative_tail);
        }
    }

    #[test]
    fn static_dual_loadimage_reference_latent_keeps_primary_and_reference_roles() {
        let mut graph: Value = serde_json::from_str(include_str!(
            "../../../workflows/flux2-klein-4b-edit-starter.api.json"
        ))
        .unwrap();
        let nodes = graph.as_object_mut().unwrap();
        nodes.insert(
            "20".into(),
            json!({"class_type":"LoadImage","inputs":{"image":"reference.png"}}),
        );
        nodes.insert(
            "21".into(),
            json!({"class_type":"ImageScaleToTotalPixels","inputs":{"image":["20",0],"upscale_method":"nearest-exact","megapixels":1,"resolution_steps":1}}),
        );
        nodes.insert(
            "22".into(),
            json!({"class_type":"VAEEncode","inputs":{"pixels":["21",0],"vae":["3",0]}}),
        );
        nodes.insert(
            "23".into(),
            json!({"class_type":"ReferenceLatent","inputs":{"conditioning":["10",0],"latent":["22",0]}}),
        );
        nodes.insert(
            "24".into(),
            json!({"class_type":"ReferenceLatent","inputs":{"conditioning":["11",0],"latent":["22",0]}}),
        );
        nodes
            .get_mut("14")
            .and_then(|node| node.get_mut("inputs"))
            .and_then(Value::as_object_mut)
            .unwrap()
            .insert("positive".into(), json!(["23", 0]));
        nodes
            .get_mut("14")
            .and_then(|node| node.get_mut("inputs"))
            .and_then(Value::as_object_mut)
            .unwrap()
            .insert("negative".into(), json!(["24", 0]));

        let mapping = inspect_workflow_json(&graph.to_string(), None)
            .unwrap()
            .detected_mapping;
        assert!(mapping.supports_multi_reference);
        assert_eq!(
            mapping
                .input_image
                .as_ref()
                .map(|value| value.node_id.as_str()),
            Some("4")
        );
        assert_eq!(
            mapping
                .reference_image
                .as_ref()
                .map(|value| value.node_id.as_str()),
            Some("20")
        );
        let primary_image = ("primary.png".into(), "image/png".into(), vec![1]);
        let error = require_primary_image(&mapping, Some(&primary_image), &[]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "当前工作流包含静态参考图节点（图2），请先在工作台添加参考图后再生成"
        );
    }

    #[test]
    fn flux2_klein_txt2img_sniffs_dimensions_and_runtime_overrides() {
        let graph: Value = serde_json::from_str(include_str!(
            "../../../workflows/flux2-klein-4b-txt2img-starter.api.json"
        ))
        .unwrap();
        let inspected = inspect_workflow_json(&graph.to_string(), None).unwrap();
        let workflow = ComfyWorkflowItem {
            id: "klein-txt2img".into(),
            name: "FLUX.2 Klein 4B text-to-image".into(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: inspected.normalized_json,
            mapping: inspected.detected_mapping,
        };
        assert!(workflow.mapping.input_image.is_none());
        assert!(workflow.mapping.negative_prompt.is_none());
        assert_eq!(
            workflow
                .mapping
                .width
                .as_ref()
                .map(|field| (field.node_id.as_str(), field.field.as_str())),
            Some(("6", "value"))
        );
        assert_eq!(
            workflow
                .mapping
                .height
                .as_ref()
                .map(|field| (field.node_id.as_str(), field.field.as_str())),
            Some(("7", "value"))
        );

        let patched = patch_workflow_for_run(
            &workflow,
            &test_generate_request(),
            &klein_catalog(),
            None,
            None,
            &[],
            None,
            0,
        )
        .unwrap();
        assert_eq!(patched["4"]["inputs"]["text"], "中文电影级人像");
        assert_eq!(patched["9"]["inputs"]["steps"], 9);
        assert_eq!(patched["10"]["inputs"]["cfg"], 1.2);
        assert_eq!(patched["12"]["inputs"]["noise_seed"], 42);
        assert_eq!(patched["6"]["inputs"]["value"], 1024);
        assert_eq!(patched["7"]["inputs"]["value"], 1024);
    }

    #[test]
    fn flux2_klein_edit_injects_single_capture_and_preserves_dynamic_image_dimensions() {
        let graph: Value = serde_json::from_str(include_str!(
            "../../../workflows/flux2-klein-4b-edit-starter.api.json"
        ))
        .unwrap();
        let inspected = inspect_workflow_json(&graph.to_string(), None).unwrap();
        let workflow = ComfyWorkflowItem {
            id: "klein-edit".into(),
            name: "FLUX.2 Klein 4B edit".into(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: inspected.normalized_json,
            mapping: inspected.detected_mapping,
        };
        let patched = patch_workflow_for_run(
            &workflow,
            &test_generate_request(),
            &klein_catalog(),
            Some("captured-selection.png"),
            None,
            &[],
            None,
            0,
        )
        .unwrap();
        assert_eq!(patched["4"]["inputs"]["image"], "captured-selection.png");
        assert_eq!(patched["13"]["inputs"]["steps"], 9);
        assert_eq!(patched["14"]["inputs"]["cfg"], 1.2);
        assert_eq!(patched["16"]["inputs"]["noise_seed"], 42);
        assert_eq!(patched["12"]["inputs"]["width"], json!(["6", 0]));
        assert_eq!(patched["12"]["inputs"]["height"], json!(["6", 1]));
        assert_eq!(patched["13"]["inputs"]["width"], json!(["6", 0]));
        assert_eq!(patched["13"]["inputs"]["height"], json!(["6", 1]));
    }

    #[test]
    fn sampler_custom_progress_uses_event_node_id_for_display_name() {
        let mut titles = HashMap::new();
        titles.insert("17".to_string(), "SamplerCustomAdvanced".to_string());
        let data = json!({"node":"17","value":2,"max":4});
        assert_eq!(
            progress_node_title(&data, &titles, "previous node"),
            "SamplerCustomAdvanced"
        );
    }

    #[test]
    fn api_routes_are_preferred_and_legacy_routes_are_available() {
        assert_eq!(
            comfy_route_url("http://localhost:8188", "queue", true),
            "http://localhost:8188/api/queue"
        );
        assert_eq!(
            comfy_route_url("http://localhost:8188", "/queue", false),
            "http://localhost:8188/queue"
        );
    }

    #[tokio::test]
    async fn api_get_falls_back_to_legacy_path_after_404() {
        use axum::routing::get;
        use axum::{Json, Router};
        let app = Router::new().route(
            "/system_stats",
            get(|| async { Json(json!({"legacy":true})) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let response = comfy_get_response(&Client::new(), &base, "", "system_stats")
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.json::<Value>().await.unwrap()["legacy"], true);
        server.abort();
    }

    #[tokio::test]
    async fn api_post_falls_back_to_legacy_path_after_404() {
        use axum::routing::post;
        use axum::{Json, Router};
        let app = Router::new().route(
            "/prompt",
            post(|Json(payload): Json<Value>| async move { Json(json!({"received":payload})) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let response = comfy_post_json_response(
            &Client::new(),
            &base,
            "",
            "prompt",
            &json!({"prompt":{"1":{}}}),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(
            response.json::<Value>().await.unwrap()["received"]["prompt"]["1"].is_object(),
            true
        );
        server.abort();
    }

    #[test]
    fn object_info_catalog_choices_are_extracted() {
        let info = json!({
            "CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["RealVisXL.safetensors","Other.safetensors"]]}}},
            "KSampler":{"input":{"required":{"sampler_name":[["euler","dpmpp_2m"],{"tooltip":"Sampler"}],"scheduler":[["normal","karras"]]}}}
        });
        assert_eq!(
            extract_comfy_choices(&info, "CheckpointLoaderSimple", "ckpt_name"),
            vec!["RealVisXL.safetensors", "Other.safetensors"]
        );
        assert_eq!(
            extract_comfy_choices(&info, "KSampler", "sampler_name"),
            vec!["euler", "dpmpp_2m"]
        );
        assert_eq!(
            extract_comfy_choices(&info, "KSampler", "scheduler"),
            vec!["normal", "karras"]
        );
    }

    #[test]
    fn object_info_catalog_merges_checkpoint_and_clip_loader_variants_sorted_unique() {
        let info = json!({
            "CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["z-model.safetensors","shared.safetensors"]]}}},
            "CheckpointLoader":{"input":{"required":{"ckpt_name":[["a-model.safetensors","shared.safetensors"]]}}},
            "DualCLIPLoader":{"input":{"required":{"clip_name1":[["t5xxl.safetensors","shared-clip.safetensors"]],"clip_name2":[["clip_l.safetensors"]]}}},
            "CLIPLoader":{"input":{"required":{"clip_name":[["clip_l.safetensors","clip_g.safetensors"]]}}}
        });
        let catalog = extract_comfy_catalog(&info);
        assert_eq!(
            catalog.checkpoints,
            vec![
                "a-model.safetensors",
                "shared.safetensors",
                "z-model.safetensors"
            ]
        );
        assert_eq!(
            catalog.clips,
            vec![
                "clip_g.safetensors",
                "clip_l.safetensors",
                "shared-clip.safetensors",
                "t5xxl.safetensors"
            ]
        );
    }

    #[test]
    fn checkpoint_is_automatically_rebound_to_installed_model() {
        let graph = json!({"1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"sd_xl_base_1.0.safetensors"}}});
        let inspected =
            inspect_workflow_json(&graph.to_string(), Some("SDXL".to_string())).unwrap();
        let workflow = ComfyWorkflowItem {
            id: "test".into(),
            name: "SDXL".into(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: inspected.normalized_json,
            mapping: inspected.detected_mapping,
        };
        let mut prompt = workflow.workflow_json.as_object().unwrap().clone();
        let catalog = ComfyModelCatalog {
            checkpoints: vec!["RealVisXL_V5.0_Lightning_fp16.safetensors".into()],
            ..Default::default()
        };
        bind_workflow_models(&mut prompt, &workflow, None, &catalog).unwrap();
        assert_eq!(
            prompt["1"]["inputs"]["ckpt_name"],
            "RealVisXL_V5.0_Lightning_fp16.safetensors"
        );

        bind_workflow_models(
            &mut prompt,
            &workflow,
            Some("RealVisXL_V5.0_Lightning_fp16.safetensors"),
            &catalog,
        )
        .unwrap();
        assert_eq!(
            prompt["1"]["inputs"]["ckpt_name"],
            "RealVisXL_V5.0_Lightning_fp16.safetensors"
        );
    }

    #[test]
    fn mixed_checkpoint_and_unet_follow_sampler_primary_model_and_check_every_loader() {
        let graph = json!({
            "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"installed-checkpoint.safetensors"}},
            "2":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"second-checkpoint.safetensors"}},
            "3":{"class_type":"UNETLoader","inputs":{"unet_name":"main-unet.safetensors"}},
            "4":{"class_type":"KSampler","inputs":{"model":["3",0],"seed":123,"steps":20,"cfg":7.0,"sampler_name":"euler","scheduler":"normal","denoise":1.0}}
        });
        let inspected =
            inspect_workflow_json(&graph.to_string(), Some("Mixed model graph".into())).unwrap();
        assert_eq!(
            inspected.detected_mapping.primary_model_type.as_deref(),
            Some("unet")
        );
        assert_eq!(
            inspected
                .detected_mapping
                .primary_model
                .as_ref()
                .map(|node| node.node_id.as_str()),
            Some("3")
        );
        assert_eq!(inspected.detected_mapping.model_loaders.len(), 3);
        assert!(inspected.detected_mapping.checkpoint.is_none());
        assert_eq!(
            inspected
                .detected_mapping
                .unet
                .as_ref()
                .map(|node| node.node_id.as_str()),
            Some("3")
        );

        let workflow = ComfyWorkflowItem {
            id: "mixed".into(),
            name: "Mixed model graph".into(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: inspected.normalized_json,
            mapping: inspected.detected_mapping,
        };
        let mut prompt = workflow.workflow_json.as_object().unwrap().clone();
        let catalog = ComfyModelCatalog {
            checkpoints: vec![
                "installed-checkpoint.safetensors".into(),
                "second-checkpoint.safetensors".into(),
            ],
            unets: vec![
                "main-unet.safetensors".into(),
                "selected-unet.safetensors".into(),
            ],
            ..Default::default()
        };
        bind_workflow_models(
            &mut prompt,
            &workflow,
            Some("selected-unet.safetensors"),
            &catalog,
        )
        .unwrap();
        assert_eq!(
            prompt["3"]["inputs"]["unet_name"],
            "selected-unet.safetensors"
        );
        assert_eq!(
            prompt["1"]["inputs"]["ckpt_name"],
            "installed-checkpoint.safetensors"
        );

        let incomplete_catalog = ComfyModelCatalog {
            checkpoints: vec!["installed-checkpoint.safetensors".into()],
            unets: vec![
                "main-unet.safetensors".into(),
                "selected-unet.safetensors".into(),
            ],
            ..Default::default()
        };
        let error = bind_workflow_models(
            &mut prompt,
            &workflow,
            Some("selected-unet.safetensors"),
            &incomplete_catalog,
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("Checkpoint (second-checkpoint.safetensors)"),
            "{}",
            error
        );
    }

    #[test]
    fn split_flux_workflow_reports_missing_model_files_in_chinese() {
        let graph = json!({
            "1":{"class_type":"UNETLoader","inputs":{"unet_name":"flux1-dev.safetensors"}},
            "2":{"class_type":"DualCLIPLoader","inputs":{"clip_name1":"t5xxl_fp16.safetensors","clip_name2":"clip_l.safetensors"}},
            "3":{"class_type":"VAELoader","inputs":{"vae_name":"ae.safetensors"}}
        });
        let inspected = inspect_workflow_json(&graph.to_string(), None).unwrap();
        let workflow = ComfyWorkflowItem {
            id: "flux".into(),
            name: "Flux".into(),
            description: String::new(),
            updated_at: String::new(),
            workflow_json: inspected.normalized_json,
            mapping: inspected.detected_mapping,
        };
        let mut prompt = workflow.workflow_json.as_object().unwrap().clone();
        let err = bind_workflow_models(&mut prompt, &workflow, None, &ComfyModelCatalog::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("UNET (flux1-dev.safetensors)"), "{}", err);
        assert!(err.contains("CLIP (t5xxl_fp16.safetensors)"), "{}", err);
        assert!(err.contains("VAE (ae.safetensors)"), "{}", err);
    }

    #[test]
    fn node_validation_errors_are_translated_to_chinese() {
        let error = json!({"node_errors":{"1":{"class_type":"CheckpointLoaderSimple","errors":[{"type":"value_not_in_list","details":"ckpt_name: 'sd_xl_base_1.0.safetensors' not in ['RealVisXL.safetensors']"}]}}});
        let message = format_node_errors(&error["node_errors"]);
        assert!(message.contains("CheckpointLoaderSimple"));
        assert!(message.contains("ckpt_name"));
        assert!(message.contains("未在本机 ComfyUI 安装"));
    }

    #[test]
    fn builtin_workflow_seed_contains_ready_sdxl_templates() {
        let seeded = builtin_comfy_workflows();
        assert_eq!(seeded.len(), 4);
        assert!(seeded
            .iter()
            .any(|item| item.name.contains("选区重绘") && item.mapping.input_image.is_some()));
        assert!(seeded
            .iter()
            .any(|item| item.name.contains("灵感生成") && item.mapping.input_image.is_none()));
        assert_eq!(builtin_comfy_workflow_templates().len(), 5);
    }
}
