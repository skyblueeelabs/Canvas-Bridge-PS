use crate::models::SdLoraSelection;
use serde_json::json;

use super::balance::*;
use super::gemini::*;
use super::openai::*;
use super::polish::*;
use super::runninghub::*;
use super::sd_webui::*;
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
        openai_v1_url(
            "https://ark.cn-beijing.volces.com/api/v3",
            "images/generations"
        ),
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
    let top_arr: Value =
        serde_json::from_str(r#"["flux-pro",{"model_name":"grok-2-image"}]"#).unwrap();
    assert_eq!(
        extract_model_ids_from_json(&top_arr),
        vec!["flux-pro".to_string(), "grok-2-image".to_string()]
    );
    let empty: Value = serde_json::from_str(r#"{"data":[]}"#).unwrap();
    assert!(extract_model_ids_from_json(&empty).is_empty());
}

#[test]
fn test_runninghub_helpers() {
    assert_eq!(
        resolve_runninghub_v2_slug("nano-banana-pro"),
        ("rhart-image-n-pro-official", true)
    );
    assert_eq!(
        resolve_runninghub_v2_slug("nano-banana-2"),
        ("rhart-image-n-g31-flash-official", false)
    );
    assert_eq!(
        resolve_runninghub_v2_slug("flux-2-dev"),
        ("rhart-image/f-2-dev", true)
    );
    assert_eq!(
        normalize_runninghub_origin("https://www.runninghub.cn/openapi/v2/"),
        "https://www.runninghub.cn"
    );
    assert_eq!(
        normalize_runninghub_origin("https://www.runninghub.cn/v1"),
        "https://www.runninghub.cn"
    );
    assert_eq!(normalize_runninghub_origin(""), "https://www.runninghub.cn");
    assert_eq!(
        parse_runninghub_webapp_spec("1877265245566922753"),
        (
            "1877265245566922753".to_string(),
            "1".to_string(),
            "2".to_string()
        )
    );
    assert_eq!(
        parse_runninghub_webapp_spec("1877265245566922753:3:9"),
        (
            "1877265245566922753".to_string(),
            "3".to_string(),
            "9".to_string()
        )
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
    assert_eq!(
        pick_chat_model_from_list(&list).as_deref(),
        Some("deepseek-flash")
    );
    assert!(pick_chat_model_from_list(&["qwen-image-2.0".to_string()]).is_none());
}

#[test]
fn test_closest_aspect_ratio() {
    assert_eq!(
        closest_aspect_ratio(1000, 1000, GEMINI_ASPECT_RATIOS),
        "1:1"
    );
    assert_eq!(
        closest_aspect_ratio(1920, 1080, GEMINI_ASPECT_RATIOS),
        "16:9"
    );
    assert_eq!(
        closest_aspect_ratio(1080, 1920, GEMINI_ASPECT_RATIOS),
        "9:16"
    );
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
    use axum::{
        routing::{get, post},
        Json, Router,
    };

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
    assert!(fetched
        .image_models
        .contains(&"illustriousXL_v10.safetensors [abc123]".to_string()));
    assert!(fetched
        .image_models
        .contains(&"my-custom-sd.safetensors".to_string()));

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
        None,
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
    let out_t2i = generate_images(&http, &profile, &req_t2i, vec![], None)
        .await
        .unwrap();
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
        )
        .route(
            "/sdapi/v1/options",
            get(|| async {
                Json(json!({
                    "sd_model_checkpoint": "juggernautXL_v9Rundiffusion.safetensors",
                    "CLIP_stop_at_last_layers": 2
                }))
            }),
        )
        .route(
            "/sdapi/v1/memory",
            get(|| async {
                // 标准 AUTOMATIC1111 / Forge 真实返回结构：ram + cuda.system
                Json(json!({
                    "ram": { "free": 17179869184.0, "total": 34359738368.0, "used": 17179869184.0 },
                    "cuda": {
                        "system": { "free": 6442450944.0, "total": 12884901888.0, "used": 6442450944.0 },
                        "active": { "current": 1073741824.0, "peak": 2147483648.0 }
                    }
                }))
            }),
        )
        .route(
            "/sdapi/v1/progress",
            get(|| async {
                Json(json!({
                    "progress": 0.4,
                    "state": { "job_count": 3, "job_no": 1 }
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

    // 6. Local SD WebUI（真实探测 /options + /memory + /queue-status：当前模型、显存、队列）
    let sd = fetch_provider_balance(
        &http,
        &make_profile(ProviderProtocol::SdWebUi, "sdwebui", ""),
    )
    .await
    .unwrap();
    assert!(sd.supported);
    assert_eq!(sd.summary, "显存 6.0/12.0GB");
    assert!(sd.detail.contains("模型：juggernautXL_v9Rundiffusion.safetensors"));
    assert!(sd.detail.contains("设备：CUDA"));
    assert!(sd.detail.contains("队列 3"));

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
        None,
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
    let (sz, q) =
        resolve_openai_size_and_quality("seedream-v4", "https://tokeness.ai/v1", &base_req);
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

#[test]
fn test_comfyui_inspect_and_auto_mapping() {
    // 1. 普通 UI 格式 JSON 应返回清晰的 Export (API) 引导错误
    let ui_json = r#"{"nodes":[{"id":1,"type":"KSampler"}],"links":[[1,2,0,3,0,"IMAGE"]]}"#;
    let err = comfyui::inspect_workflow_json(ui_json, None).unwrap_err();
    assert!(err.to_string().contains("Export (API)"));

    // 2. 含 FluxGuidance 跨节点上游追溯 + 主图/参考图区分 + KSampler + SaveImage
    let api_json = json!({
        "3": {
            "class_type": "KSampler",
            "_meta": { "title": "主采样器" },
            "inputs": {
                "seed": 42,
                "steps": 20,
                "cfg": 1.0,
                "denoise": 0.55,
                "positive": ["12", 0],
                "negative": ["7", 0],
                "latent_image": ["5", 0]
            }
        },
        "5": {
            "class_type": "EmptySD3LatentImage",
            "inputs": { "width": 1024, "height": 1024, "batch_size": 1 }
        },
        "6": {
            "class_type": "CLIPTextEncode",
            "_meta": { "title": "正向提示词" },
            "inputs": { "text": "default pos", "clip": ["4", 1] }
        },
        "7": {
            "class_type": "CLIPTextEncode",
            "_meta": { "title": "负向提示词" },
            "inputs": { "text": "ugly", "clip": ["4", 1] }
        },
        "10": {
            "class_type": "LoadImage",
            "_meta": { "title": "PS 选区原图" },
            "inputs": { "image": "placeholder.png" }
        },
        "11": {
            "class_type": "LoadImage",
            "_meta": { "title": "参考风格图 Ref" },
            "inputs": { "image": "ref.png" }
        },
        "12": {
            "class_type": "FluxGuidance",
            "inputs": { "guidance": 3.5, "conditioning": ["6", 0] }
        },
        "9": {
            "class_type": "SaveImage",
            "inputs": { "filename_prefix": "ComfyUI", "images": ["8", 0] }
        }
    })
    .to_string();

    let inspected =
        comfyui::inspect_workflow_json(&api_json, Some("Flux 修图".to_string())).unwrap();
    assert_eq!(inspected.node_count, 8);
    let m = &inspected.detected_mapping;
    assert_eq!(
        m.positive_prompt
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("6", "text"))
    );
    assert_eq!(
        m.negative_prompt
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("7", "text"))
    );
    assert_eq!(
        m.input_image
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("10", "image"))
    );
    assert_eq!(
        m.reference_image
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("11", "image"))
    );
    assert_eq!(
        m.seed
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("3", "seed"))
    );
    assert_eq!(
        m.steps
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("3", "steps"))
    );
    assert_eq!(
        m.denoise
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("3", "denoise"))
    );
    assert_eq!(m.output_node_id.as_deref(), Some("9"));
}

#[test]
fn test_comfyui_extract_prompt_from_png() {
    // 构造一个带 tEXt chunk (key="prompt") 的合法最小 PNG
    let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 40, 80, 255]));
    let mut base_png = Vec::new();
    img.write_to(&mut Cursor::new(&mut base_png), ImageFormat::Png)
        .unwrap();

    // 在 IEND 前插入 tEXt chunk
    let iend_pos = base_png.len() - 12;
    let prompt_payload =
        b"prompt\0{\"6\":{\"class_type\":\"CLIPTextEncode\",\"inputs\":{\"text\":\"hi\"}}}";
    let mut with_text = Vec::new();
    with_text.extend_from_slice(&base_png[..iend_pos]);
    with_text.extend_from_slice(&(prompt_payload.len() as u32).to_be_bytes());
    with_text.extend_from_slice(b"tEXt");
    with_text.extend_from_slice(prompt_payload);
    with_text.extend_from_slice(&[0u8; 4]); // CRC placeholder (extractor only scans chunk framing)
    with_text.extend_from_slice(&base_png[iend_pos..]);

    let extracted =
        comfyui::extract_prompt_json_from_png(&with_text).expect("should extract prompt");
    let inspected = comfyui::inspect_workflow_json(&extracted, None).unwrap();
    assert_eq!(inspected.node_count, 1);
    assert_eq!(
        inspected
            .detected_mapping
            .positive_prompt
            .as_ref()
            .map(|r| r.node_id.as_str()),
        Some("6")
    );
}

#[test]
fn test_comfyui_extract_prompt_from_png_itxt() {
    let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 40, 80, 255]));
    let mut base_png = Vec::new();
    img.write_to(&mut Cursor::new(&mut base_png), ImageFormat::Png)
        .unwrap();
    let iend_pos = base_png.len() - 12;
    let json_text = r#"{"6":{"class_type":"CLIPTextEncode","inputs":{"text":"hi"}}}"#;

    let mut payload = Vec::new();
    payload.extend_from_slice(b"prompt\0");
    payload.push(0); // compression flag = uncompressed
    payload.push(0); // compression method
    payload.extend_from_slice(b"en\0"); // language tag
    payload.extend_from_slice(b"prompt\0"); // translated keyword
    payload.extend_from_slice(json_text.as_bytes());

    let mut with_itxt = Vec::new();
    with_itxt.extend_from_slice(&base_png[..iend_pos]);
    with_itxt.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    with_itxt.extend_from_slice(b"iTXt");
    with_itxt.extend_from_slice(&payload);
    with_itxt.extend_from_slice(&[0u8; 4]); // CRC placeholder
    with_itxt.extend_from_slice(&base_png[iend_pos..]);

    let extracted =
        comfyui::extract_prompt_json_from_png(&with_itxt).expect("should extract iTXt prompt");
    let inspected = comfyui::inspect_workflow_json(&extracted, None).unwrap();
    assert_eq!(inspected.node_count, 1);
    assert_eq!(
        inspected
            .detected_mapping
            .positive_prompt
            .as_ref()
            .map(|r| r.node_id.as_str()),
        Some("6")
    );

    // 压缩 flag=1 的 iTXt 暂不支持，应返回 None
    let mut compressed_payload = payload.clone();
    compressed_payload[7] = 1;
    let mut compressed_png = Vec::new();
    compressed_png.extend_from_slice(&base_png[..iend_pos]);
    compressed_png.extend_from_slice(&(compressed_payload.len() as u32).to_be_bytes());
    compressed_png.extend_from_slice(b"iTXt");
    compressed_png.extend_from_slice(&compressed_payload);
    compressed_png.extend_from_slice(&[0u8; 4]);
    compressed_png.extend_from_slice(&base_png[iend_pos..]);
    assert!(comfyui::extract_prompt_json_from_png(&compressed_png).is_none());
}

#[test]
fn test_comfyui_is_local_or_private_host() {
    for url in [
        "http://localhost:8188",
        "http://127.0.0.1:8188",
        "http://127.10.20.30:8188",
        "http://[::1]:8188",
        "http://10.1.2.3:8188",
        "http://192.168.1.50:8188",
        "http://172.16.0.1:8188",
        "http://172.31.255.10:8188",
        "http://169.254.10.20:8188",
        "http://100.64.0.1:8188",
        "http://100.127.255.254:8188",
        "http://[fc00::1]:8188",
        "http://[fd12:3456::1]:8188",
        "http://[fe80::1]:8188",
        "http://[febf::1]:8188",
        "http://my-comfy.local:8188",
    ] {
        assert!(
            comfyui::is_local_or_private_host(url),
            "expected local: {}",
            url
        );
    }
    for url in [
        "https://comfy.example.com",
        "http://8.8.8.8:8188",
        "http://172.15.0.1:8188",
        "http://172.32.0.1:8188",
        "http://192.169.1.1:8188",
        "http://11.0.0.1:8188",
        "http://169.255.0.1:8188",
        "http://100.63.255.255:8188",
        "http://100.128.0.1:8188",
        "http://[fbff::1]:8188",
        "http://[fec0::1]:8188",
        "http://notlocalhost.example.com",
    ] {
        assert!(
            !comfyui::is_local_or_private_host(url),
            "expected remote: {}",
            url
        );
    }
}

#[test]
fn test_comfyui_raw_ws_proxy_policy() {
    assert!(comfyui::can_use_raw_comfy_ws("http://127.0.0.1:8188", true));
    assert!(comfyui::can_use_raw_comfy_ws(
        "http://192.168.1.2:8188",
        true
    ));
    assert!(comfyui::can_use_raw_comfy_ws(
        "https://comfy.example.com",
        false
    ));
    assert!(!comfyui::can_use_raw_comfy_ws(
        "https://comfy.example.com",
        true
    ));
}

#[tokio::test]
async fn test_comfyui_mock_ws_e2e() {
    use axum::extract::ws::{Message as AxumWsMsg, WebSocketUpgrade};
    use axum::extract::{Path, Query, State};
    use axum::http::header;
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::{Arc, Mutex};
    use tokio::sync::broadcast;

    let mut out_png = Vec::new();
    let sample_img = image::RgbaImage::from_pixel(32, 24, image::Rgba([12, 180, 140, 255]));
    sample_img
        .write_to(&mut Cursor::new(&mut out_png), ImageFormat::Png)
        .unwrap();

    #[derive(Clone)]
    struct MockComfy {
        submitted_prompt: Arc<Mutex<Option<Value>>>,
        interrupted: Arc<Mutex<bool>>,
        upload_count: Arc<Mutex<usize>>,
        uploaded_mask_png: Arc<Mutex<Option<Vec<u8>>>>,
        ws_tx: broadcast::Sender<String>,
        out_png: Vec<u8>,
    }

    fn extract_png_bytes(body: &[u8]) -> Option<Vec<u8>> {
        let sig = b"\x89PNG\r\n\x1a\n";
        let start = body.windows(sig.len()).position(|w| w == sig)?;
        let end_marker = b"IEND\xae\x42\x60\x82";
        let rel_end = body[start..]
            .windows(end_marker.len())
            .position(|w| w == end_marker)?;
        Some(body[start..start + rel_end + end_marker.len()].to_vec())
    }

    let (ws_tx, _) = broadcast::channel::<String>(32);
    let state = MockComfy {
        submitted_prompt: Arc::new(Mutex::new(None)),
        interrupted: Arc::new(Mutex::new(false)),
        upload_count: Arc::new(Mutex::new(0)),
        uploaded_mask_png: Arc::new(Mutex::new(None)),
        ws_tx,
        out_png,
    };

    let app = Router::new()
        .route(
            "/system_stats",
            get(|| async {
                Json(json!({
                    "system": { "comfyui_version": "0.3.18" },
                    "devices": [{
                        "name": "cuda:0 NVIDIA GeForce RTX 4090 : cudaMallocAsync",
                        "vram_total": 25769803776.0,
                        "vram_free": 17179869184.0
                    }]
                }))
            }),
        )
        .route(
            "/queue",
            get(|| async { Json(json!({ "queue_running": [], "queue_pending": [] })) })
                .post(|| async { Json(json!({ "ok": true })) }),
        )
        .route(
            "/object_info/{class_name}",
            get(|Path(class_name): Path<String>| async move {
                if class_name == "KSampler" {
                    Json(json!({"KSampler":{"input":{"required":{"sampler_name":[["euler"]],"scheduler":[["normal"]]}}}}))
                } else {
                    Json(json!({}))
                }
            }),
        )
        .route(
            "/upload/image",
            post(
                |State(st): State<MockComfy>, body: axum::body::Bytes| async move {
                    let upload_index = {
                        let mut count = st.upload_count.lock().unwrap();
                        *count += 1;
                        *count
                    };
                    let name = if upload_index == 1 {
                        "uploaded_canvas.png"
                    } else {
                        "uploaded_mask.png"
                    };
                    if upload_index == 2 {
                        if let Some(png) = extract_png_bytes(&body) {
                            *st.uploaded_mask_png.lock().unwrap() = Some(png);
                        }
                    }
                    Json(json!({
                        "name": name,
                        "subfolder": "",
                        "type": "input"
                    }))
                },
            ),
        )
        .route(
            "/ws",
            get(|ws: WebSocketUpgrade, State(st): State<MockComfy>| async move {
                let mut rx = st.ws_tx.subscribe();
                ws.on_upgrade(move |mut socket| async move {
                    while let Ok(msg) = rx.recv().await {
                        if socket.send(AxumWsMsg::Text(msg.into())).await.is_err() {
                            break;
                        }
                    }
                })
            }),
        )
        .route(
            "/prompt",
            post(|State(st): State<MockComfy>, Json(body): Json<Value>| async move {
                *st.submitted_prompt.lock().unwrap() = body.get("prompt").cloned();
                let tx = st.ws_tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    let _ = tx.send(json!({"type":"execution_start","data":{"prompt_id":"pid-1"}}).to_string());
                    let _ = tx.send(json!({"type":"executing","data":{"prompt_id":"pid-1","node":"3"}}).to_string());
                    let _ = tx.send(json!({"type":"progress","data":{"prompt_id":"pid-1","value":1,"max":2}}).to_string());
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    let _ = tx.send(json!({"type":"progress","data":{"prompt_id":"pid-1","value":2,"max":2}}).to_string());
                    let _ = tx.send(json!({"type":"executing","data":{"prompt_id":"pid-1","node":null}}).to_string());
                });
                Json(json!({ "prompt_id": "pid-1" }))
            }),
        )
        .route(
            "/history/{pid}",
            get(|Path(pid): Path<String>| async move {
                Json(json!({
                    pid: {
                        "status": { "status_str": "success" },
                        "outputs": {
                            "9": {
                                "images": [{
                                    "filename": "ComfyUI_00001_.png",
                                    "subfolder": "",
                                    "type": "output"
                                }]
                            }
                        }
                    }
                }))
            }),
        )
        .route(
            "/view",
            get(|Query(_q): Query<std::collections::HashMap<String, String>>, State(st): State<MockComfy>| async move {
                ([(header::CONTENT_TYPE, "image/png")], st.out_png.clone()).into_response()
            }),
        )
        .route(
            "/interrupt",
            post(|State(st): State<MockComfy>| async move {
                *st.interrupted.lock().unwrap() = true;
                Json(json!({ "ok": true }))
            }),
        )
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let profile = ProviderProfile {
        id: "p-comfy".to_string(),
        name: "本地 ComfyUI".to_string(),
        protocol: ProviderProtocol::ComfyUi,
        preset_tag: "comfyui".to_string(),
        base_url: format!("http://{}", addr),
        website_url: String::new(),
        api_key: String::new(),
        default_model: "SDXL 修图".to_string(),
        image_models: vec![],
        all_models: vec![],
        custom_models: vec![],
        enabled_image_models: vec![],
        enabled_text_models: vec![],
        auth_code: String::new(),
        polish_model: String::new(),
        supports_image: true,
        supports_text: false,
    };

    // 1. 验证显存/GPU 状态探测
    let proxy_client = reqwest::Client::new();
    let status = comfyui::fetch_comfyui_status(&proxy_client, &profile)
        .await
        .unwrap();
    assert!(status.supported);
    assert!(
        status.summary.contains("显存"),
        "got summary: {}",
        status.summary
    );
    assert!(
        status.detail.contains("RTX 4090"),
        "got detail: {}",
        status.detail
    );

    // 2. 验证完整工作流生成 + WS 实时步数回调
    let wf_json = json!({
        "3": {
            "class_type": "KSampler",
            "_meta": { "title": "KSampler" },
            "inputs": { "seed": 1, "steps": 20, "cfg": 7.0, "denoise": 0.5, "positive": ["6", 0] }
        },
        "6": {
            "class_type": "CLIPTextEncode",
            "inputs": { "text": "" }
        },
        "10": {
            "class_type": "LoadImage",
            "inputs": { "image": "init.png" }
        },
        "11": {
            "class_type": "LoadImageMask",
            "_meta": { "title": "选区蒙版" },
            "inputs": { "image": "mask.png" }
        },
        "9": {
            "class_type": "SaveImage",
            "inputs": { "images": ["3", 0] }
        }
    });
    let inspected = comfyui::inspect_workflow_json(&wf_json.to_string(), None).unwrap();
    let wf_item = crate::models::ComfyWorkflowItem {
        id: "wf_test".to_string(),
        name: "SDXL 修图".to_string(),
        description: String::new(),
        updated_at: String::new(),
        workflow_json: inspected.normalized_json,
        mapping: inspected.detected_mapping,
    };
    assert_eq!(
        wf_item
            .mapping
            .mask_image
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("11", "image"))
    );
    assert_eq!(
        wf_item
            .mapping
            .input_image
            .as_ref()
            .map(|r| r.node_id.as_str()),
        Some("10")
    );

    let req = GenerateRequest {
        profile_id: "p-comfy".to_string(),
        model: "SDXL 修图".to_string(),
        prompt: "cyberpunk neon jacket".to_string(),
        aspect_ratio: "1:1".to_string(),
        size: "auto".to_string(),
        resolution_tier: "1K".to_string(),
        count: 1,
        denoising_strength: Some(0.42),
        steps: Some(18),
        cfg_scale: Some(6.5),
        sd_seed: Some(12345),
        ..Default::default()
    };

    let progress_logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let pl_clone = progress_logs.clone();
    let on_prog: comfyui::ProgressCallback = Arc::new(move |msg| {
        pl_clone.lock().unwrap().push(msg);
    });

    let mask_png =
        crate::storage::AppStorage::encode_gray8_fast_png(2, 2, &[0, 255, 128, 64]).unwrap();
    let decoded = comfyui::generate_comfyui(
        &proxy_client,
        true, // 本地/私网主机即使代理开启也应允许原始 WS
        &profile,
        &wf_item,
        &req,
        Some((
            "canvas.png".to_string(),
            "image/png".to_string(),
            vec![1, 2, 3],
        )),
        Vec::new(),
        Some(mask_png),
        Some(on_prog),
        None,
    )
    .await
    .unwrap();

    assert_eq!(decoded.len(), 1);
    assert_eq!((decoded[0].width, decoded[0].height), (32, 24));

    // 验证提交的 prompt 确实注入了用户提示词、上传后的图像名、重绘参数与种子
    let submitted = state.submitted_prompt.lock().unwrap().clone().unwrap();
    assert_eq!(submitted["6"]["inputs"]["text"], "cyberpunk neon jacket");
    assert_eq!(submitted["10"]["inputs"]["image"], "uploaded_canvas.png");
    assert_eq!(submitted["11"]["inputs"]["image"], "uploaded_mask.png");
    assert_eq!(*state.upload_count.lock().unwrap(), 2);

    // ComfyUI 蒙版上传必须是 RGBA 且 R=G=B=gray、A=255-gray，兼容 LoadImageMask 默认 alpha 通道（alpha 会被 1-alpha 反转）
    let uploaded_mask_png = state
        .uploaded_mask_png
        .lock()
        .unwrap()
        .clone()
        .expect("uploaded mask png");
    let mask_img = image::load_from_memory(&uploaded_mask_png).expect("mask png decodes");
    assert_eq!(mask_img.color(), image::ColorType::Rgba8);
    let rgba = mask_img.to_rgba8();
    assert_eq!(rgba.dimensions(), (2, 2));
    assert_eq!(rgba.get_pixel(0, 0).0, [0, 0, 0, 255]);
    assert_eq!(rgba.get_pixel(1, 0).0, [255, 255, 255, 0]);
    assert_eq!(rgba.get_pixel(0, 1).0, [128, 128, 128, 127]);
    assert_eq!(rgba.get_pixel(1, 1).0, [64, 64, 64, 191]);
    assert_eq!(submitted["3"]["inputs"]["seed"], 12345);
    assert_eq!(submitted["3"]["inputs"]["steps"], 18);
    assert_eq!(submitted["3"]["inputs"]["denoise"], 0.42);

    // 验证实时 WS 进度日志收到采样步数（await 前释放锁避免 clippy::await_holding_lock）
    {
        let logs = progress_logs.lock().unwrap();
        assert!(
            logs.iter()
                .any(|l| l.contains("2/2") || l.contains("KSampler")),
            "expected WS progress logs, got: {:?}",
            *logs
        );
    }

    // 3. 队列中已无该 prompt（非运行中）时只移出队列，不触发全局 /interrupt
    comfyui::interrupt_comfyui_run(&profile.base_url, "", "pid-1", None).await;
    assert!(!*state.interrupted.lock().unwrap());

    server.abort();
}

#[tokio::test]
async fn test_comfyui_interrupt_only_for_running_prompt() {
    use axum::extract::State;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct QueueMock {
        running: Arc<Mutex<Vec<String>>>,
        pending: Arc<Mutex<Vec<String>>>,
        fail_queue_get: Arc<Mutex<bool>>,
        deleted: Arc<Mutex<Vec<String>>>,
        interrupt_calls: Arc<Mutex<u32>>,
    }

    let state = QueueMock::default();
    let app = Router::new()
        .route(
            "/queue",
            get(|State(st): State<QueueMock>| async move {
                if *st.fail_queue_get.lock().unwrap() {
                    return Err((
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({ "error": "queue unavailable" })),
                    ));
                }
                let running: Vec<Value> = st
                    .running
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|id| json!([0, id, {}, {}, []]))
                    .collect();
                let pending: Vec<Value> = st
                    .pending
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|id| json!([0, id, {}, {}, []]))
                    .collect();
                Ok::<_, (axum::http::StatusCode, Json<Value>)>(Json(json!({
                    "queue_running": running,
                    "queue_pending": pending
                })))
            })
            .post(
                |State(st): State<QueueMock>, Json(body): Json<Value>| async move {
                    if let Some(del) = body.get("delete").and_then(|v| v.as_array()) {
                        for id in del.iter().filter_map(|v| v.as_str()) {
                            st.deleted.lock().unwrap().push(id.to_string());
                        }
                    }
                    Json(json!({ "ok": true }))
                },
            ),
        )
        .route(
            "/interrupt",
            post(|State(st): State<QueueMock>| async move {
                *st.interrupt_calls.lock().unwrap() += 1;
                Json(json!({ "ok": true }))
            }),
        )
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);

    // 仅在 queue_pending 中：发送 delete，但不调用 /interrupt
    state
        .pending
        .lock()
        .unwrap()
        .push("pid-pending".to_string());
    comfyui::interrupt_comfyui_run(&base, "", "pid-pending", None).await;
    assert_eq!(*state.interrupt_calls.lock().unwrap(), 0);
    assert!(state
        .deleted
        .lock()
        .unwrap()
        .iter()
        .any(|id| id == "pid-pending"));

    // 在 queue_running 中：发送 delete 并调用 /interrupt
    state.pending.lock().unwrap().clear();
    state
        .running
        .lock()
        .unwrap()
        .push("pid-running".to_string());
    comfyui::interrupt_comfyui_run(&base, "", "pid-running", None).await;
    assert_eq!(*state.interrupt_calls.lock().unwrap(), 1);
    assert!(state
        .deleted
        .lock()
        .unwrap()
        .iter()
        .any(|id| id == "pid-running"));

    // 队列查询失败时只发送 delete，不调用全局 /interrupt
    state.running.lock().unwrap().clear();
    *state.fail_queue_get.lock().unwrap() = true;
    comfyui::interrupt_comfyui_run(&base, "", "pid-unknown", None).await;
    assert_eq!(*state.interrupt_calls.lock().unwrap(), 1);
    assert!(state
        .deleted
        .lock()
        .unwrap()
        .iter()
        .any(|id| id == "pid-unknown"));

    server.abort();
}

#[test]
fn test_comfyui_mask_node_detection_variants() {
    let graph_with_mask = |mask_node: Value| {
        json!({
            "1": {"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"sdxl.safetensors"}},
            "2": {"class_type":"CLIPTextEncode","inputs":{"text":"","clip":["1",1]}},
            "3": {"class_type":"CLIPTextEncode","_meta":{"title":"Negative Prompt"},"inputs":{"text":"","clip":["1",1]}},
            "4": {"class_type":"LoadImage","inputs":{"image":"input.png"}},
            "5": mask_node,
            "6": {"class_type":"VAEEncode","inputs":{"pixels":["4",0],"vae":["1",2]}},
            "7": {"class_type":"KSampler","inputs":{"model":["1",0],"positive":["2",0],"negative":["3",0],"latent_image":["6",0],"seed":1,"steps":20,"cfg":7.0,"denoise":0.5}},
            "8": {"class_type":"VAEDecode","inputs":{"samples":["7",0],"vae":["1",2]}},
            "9": {"class_type":"SaveImage","inputs":{"images":["8",0]}}
        })
    };

    let inspected = comfyui::inspect_workflow_json(
        &graph_with_mask(json!({
            "class_type": "LoadImageMask",
            "_meta": { "title": "蒙版" },
            "inputs": { "image": "mask.png", "channel": "alpha" }
        }))
        .to_string(),
        None,
    )
    .unwrap();
    let mapping = inspected.detected_mapping;
    assert_eq!(
        mapping
            .mask_image
            .as_ref()
            .map(|r| (r.node_id.as_str(), r.field.as_str())),
        Some(("5", "image"))
    );
    assert_eq!(
        mapping.input_image.as_ref().map(|r| r.node_id.as_str()),
        Some("4")
    );
    assert!(mapping.reference_image.is_none());

    let inspected = comfyui::inspect_workflow_json(
        &graph_with_mask(json!({
            "class_type": "LoadImage",
            "_meta": { "title": "选区蒙版 Mask" },
            "inputs": { "image": "mask.png" }
        }))
        .to_string(),
        None,
    )
    .unwrap();
    let mapping = inspected.detected_mapping;
    assert_eq!(
        mapping.mask_image.as_ref().map(|r| r.node_id.as_str()),
        Some("5")
    );
    assert_eq!(
        mapping.input_image.as_ref().map(|r| r.node_id.as_str()),
        Some("4")
    );
    assert!(mapping.reference_image.is_none());

    // 蒙版节点位于 latent 上游时不得被误判为主输入图
    let latent_mask_graph = json!({
        "1": {"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"sdxl.safetensors"}},
        "2": {"class_type":"CLIPTextEncode","inputs":{"text":"","clip":["1",1]}},
        "3": {"class_type":"CLIPTextEncode","_meta":{"title":"Negative Prompt"},"inputs":{"text":"","clip":["1",1]}},
        "5": {"class_type":"LoadImageMask","inputs":{"image":"mask.png"}},
        "6": {"class_type":"VAEEncode","inputs":{"pixels":["5",0],"vae":["1",2]}},
        "7": {"class_type":"KSampler","inputs":{"model":["1",0],"positive":["2",0],"negative":["3",0],"latent_image":["6",0],"seed":1,"steps":20,"cfg":7.0,"denoise":0.5}},
        "8": {"class_type":"VAEDecode","inputs":{"samples":["7",0],"vae":["1",2]}},
        "9": {"class_type":"SaveImage","inputs":{"images":["8",0]}}
    });
    let inspected =
        comfyui::inspect_workflow_json(&latent_mask_graph.to_string(), None).unwrap();
    let mapping = inspected.detected_mapping;
    assert_eq!(
        mapping.mask_image.as_ref().map(|r| r.node_id.as_str()),
        Some("5")
    );
    assert!(mapping.input_image.is_none());
    assert!(mapping.reference_image.is_none());
}

#[tokio::test]
async fn test_sd_webui_img2img_mask_payload() {
    use axum::{extract::State, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct SdMock {
        requests: Arc<Mutex<Vec<Value>>>,
    }

    let state = SdMock {
        requests: Arc::new(Mutex::new(Vec::new())),
    };
    let mut png_bytes = Vec::new();
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([120, 80, 200, 255]));
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .unwrap();
    let out_b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    let app = Router::new()
        .route(
            "/sdapi/v1/img2img",
            post(
                move |State(st): State<SdMock>, Json(body): Json<Value>| {
                    let b64 = out_b64.clone();
                    async move {
                        st.requests.lock().unwrap().push(body);
                        Json(json!({ "images": [b64] }))
                    }
                },
            ),
        )
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let profile = ProviderProfile {
        id: "profile-sd-mask".to_string(),
        name: "本地 SD WebUI / Forge".to_string(),
        protocol: ProviderProtocol::SdWebUi,
        preset_tag: "sdwebui".to_string(),
        base_url: format!("http://{}", addr),
        website_url: String::new(),
        api_key: String::new(),
        default_model: "local".to_string(),
        image_models: vec![],
        all_models: vec![],
        custom_models: vec![],
        enabled_image_models: vec![],
        enabled_text_models: vec![],
        auth_code: String::new(),
        polish_model: String::new(),
        supports_image: true,
        supports_text: false,
    };
    let http = Client::builder().no_proxy().build().unwrap();
    let req = GenerateRequest {
        profile_id: profile.id.clone(),
        model: "local".to_string(),
        prompt: "test mask".to_string(),
        aspect_ratio: "auto".to_string(),
        size: "auto".to_string(),
        resolution_tier: "1K".to_string(),
        count: 1,
        auto_place: false,
        fit_mode: "selection".to_string(),
        mask_feather_px: Some(12),
        ..Default::default()
    };

    let partial_mask =
        crate::storage::AppStorage::encode_gray8_fast_png(2, 2, &[0, 255, 128, 64]).unwrap();
    let out = generate_images(
        &http,
        &profile,
        &req,
        vec![("canvas.png".to_string(), "image/png".to_string(), png_bytes.clone())],
        Some(&partial_mask),
    )
    .await
    .unwrap();
    assert_eq!(out.len(), 1);

    let white_mask = crate::storage::AppStorage::encode_gray8_fast_png(2, 2, &[255; 4]).unwrap();
    let out = generate_images(
        &http,
        &profile,
        &req,
        vec![("canvas.png".to_string(), "image/png".to_string(), png_bytes)],
        Some(&white_mask),
    )
    .await
    .unwrap();
    assert_eq!(out.len(), 1);

    let expected_b64 = base64::engine::general_purpose::STANDARD.encode(&partial_mask);
    let requests = state.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["mask"].as_str(), Some(expected_b64.as_str()));
    assert_eq!(requests[0]["inpainting_mask_invert"].as_i64(), Some(0));
    assert_eq!(requests[0]["inpainting_fill"].as_i64(), Some(1));
    assert_eq!(requests[0]["mask_blur"].as_i64(), Some(12));
    assert!(requests[1].get("mask").is_none());
    assert!(requests[1].get("inpainting_mask_invert").is_none());
    assert!(requests[1].get("mask_blur").is_none());

    server.abort();
}

#[test]
fn test_parse_sd_memory_info_variants() {
    // 1. 标准 A1111 / Forge：cuda.system 优先于 ram
    let a1111 = json!({
        "ram": { "free": 17179869184.0, "total": 34359738368.0, "used": 17179869184.0 },
        "cuda": {
            "system": { "free": 4294967296.0, "total": 12884901888.0, "used": 8589934592.0 }
        }
    });
    assert_eq!(
        sd_webui::parse_sd_memory_info(&a1111),
        Some(("显存 8.0/12.0GB".to_string(), "CUDA".to_string()))
    );

    // 2. 扁平 cuda:0 兼容结构
    let flat_cuda = json!({
        "cuda:0": { "free": 6442450944.0, "total": 12884901888.0, "used": 6442450944.0 }
    });
    assert_eq!(
        sd_webui::parse_sd_memory_info(&flat_cuda),
        Some(("显存 6.0/12.0GB".to_string(), "CUDA".to_string()))
    );

    // 3. 纯 CPU（cuda 不可用）回退到 ram 并明确标注
    let cpu_only = json!({
        "ram": { "free": 8589934592.0, "total": 17179869184.0, "used": 8589934592.0 },
        "cuda": { "error": "unavailable" }
    });
    assert_eq!(
        sd_webui::parse_sd_memory_info(&cpu_only),
        Some((
            "内存 8.0/16.0GB".to_string(),
            "CPU（未检测到独显显存）".to_string()
        ))
    );
}
