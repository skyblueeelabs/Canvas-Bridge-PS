use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_capture_upload_limit_mb() -> u32 {
    128
}

pub fn default_backup_dir() -> String {
    dirs::picture_dir()
        .or_else(dirs::home_dir)
        .map(|p| p.join("CanvasBridgePS").to_string_lossy().to_string())
        .unwrap_or_else(|| "CanvasBridgePS".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderProtocol {
    OpenAiCompat,
    Gemini,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProfile {
    pub id: String,
    pub name: String,
    pub protocol: ProviderProtocol,
    pub preset_tag: String,
    pub base_url: String,
    pub api_key: String,
    pub default_model: String,
    #[serde(default)]
    pub image_models: Vec<String>,
    #[serde(default)]
    pub all_models: Vec<String>,
    /// AI 润饰提示词所用的对话模型
    #[serde(default)]
    pub polish_model: String,
    /// 该供应商是否支持图像生成
    #[serde(default = "default_true")]
    pub supports_image: bool,
    /// 该供应商是否支持文本/对话（AI 润饰）
    #[serde(default = "default_true")]
    pub supports_text: bool,
}

/// 内置供应商预设版本：老配置升级时自动补充一次国内主流厂商
pub const BUILTIN_SEED_VERSION: u32 = 3;

fn make_preset(
    id: &str,
    name: &str,
    preset_tag: &str,
    base_url: &str,
    default_model: &str,
    image_models: &[&str],
    polish_model: &str,
    extra_text_models: &[&str],
    supports_image: bool,
    supports_text: bool,
) -> ProviderProfile {
    let mut all_models: Vec<String> = Vec::new();
    for m in image_models
        .iter()
        .chain([polish_model].iter())
        .chain(extra_text_models.iter())
    {
        if !m.is_empty() && !all_models.iter().any(|x| x == m) {
            all_models.push((*m).to_string());
        }
    }
    ProviderProfile {
        id: id.to_string(),
        name: name.to_string(),
        protocol: ProviderProtocol::OpenAiCompat,
        preset_tag: preset_tag.to_string(),
        base_url: base_url.to_string(),
        api_key: String::new(),
        default_model: default_model.to_string(),
        image_models: image_models.iter().map(|s| s.to_string()).collect(),
        all_models,
        polish_model: polish_model.to_string(),
        supports_image,
        supports_text,
    }
}

/// 国内主流生图 / 大模型供应商（API Key 留空，由用户自行填写）
pub fn builtin_domestic_profiles() -> Vec<ProviderProfile> {
    vec![
        make_preset(
            "profile-dashscope",
            "阿里云百炼（通义）",
            "dashscope",
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
            "qwen-image-3.0-pro",
            &[
                "qwen-image-3.0-pro",
                "qwen-image-3.0",
                "wan2.7-image-pro",
                "wan2.7-image",
            ],
            "qwen3.7-plus",
            &["qwen4-max", "qwen3.7-plus"],
            true,
            true,
        ),
        make_preset(
            "profile-ark",
            "火山方舟（豆包）",
            "ark",
            "https://ark.cn-beijing.volces.com/api/v3",
            "doubao-seedream-5-0-pro-260628",
            &[
                "doubao-seedream-5-0-pro-260628",
                "doubao-seedream-5.0-flash",
                "doubao-seededit-3-0-i2i-250628",
            ],
            "doubao-seed-evolving",
            &["doubao-seed-1-6-250615"],
            true,
            true,
        ),
        make_preset(
            "profile-bigmodel",
            "智谱 BigModel",
            "bigmodel",
            "https://open.bigmodel.cn/api/paas/v4",
            "GLM-Image",
            &["GLM-Image", "cogview-4-250304", "cogview-3-flash"],
            "GLM-5.3-Flash",
            &["GLM-5.4", "glm-4-flash"],
            true,
            true,
        ),
        make_preset(
            "profile-siliconflow",
            "硅基流动 SiliconFlow",
            "siliconflow",
            "https://api.siliconflow.cn/v1",
            "Qwen/Qwen-Image",
            &[
                "Qwen/Qwen-Image",
                "Qwen/Qwen-Image-Edit-2509",
                "black-forest-labs/FLUX-1.1-pro",
                "black-forest-labs/FLUX.1-Kontext-pro",
            ],
            "Qwen/Qwen3-8B",
            &["deepseek-ai/DeepSeek-V3", "zai-org/GLM-5.3"],
            true,
            true,
        ),
        make_preset(
            "profile-hunyuan",
            "腾讯混元",
            "hunyuan",
            "https://api.hunyuan.cloud.tencent.com/v1",
            "hunyuan-image",
            &["hunyuan-image"],
            "hunyuan-turbos-latest",
            &["hunyuan-t1-vision-20250916", "hunyuan-standard"],
            true,
            true,
        ),
        make_preset(
            "profile-deepseek",
            "DeepSeek",
            "deepseek",
            "https://api.deepseek.com/v1",
            "",
            &[],
            "deepseek-flash",
            &["deepseek-v4-pro"],
            false,
            true,
        ),
        make_preset(
            "profile-moonshot",
            "月之暗面 Kimi",
            "moonshot",
            "https://api.moonshot.cn/v1",
            "",
            &[],
            "kimi-k3.1-pro",
            &["kimi-k3", "kimi-k2.7-code", "moonshot-v1-8k"],
            false,
            true,
        ),
        make_preset(
            "profile-minimax",
            "MiniMax",
            "minimax",
            "https://api.minimax.chat/v1",
            "",
            &[],
            "MiniMax-M4",
            &["MiniMax-M3.1-Flash", "MiniMax-M2.5"],
            false,
            true,
        ),
        make_preset(
            "profile-longcat",
            "美团 LongCat",
            "longcat",
            "https://api.longcat.chat/openai/v1",
            "",
            &[],
            "LongCat-2.6-Flash-Preview",
            &["LongCat-2.5", "LongCat-Flash-Thinking-2601"],
            false,
            true,
        ),
        make_preset(
            "profile-mimo",
            "小米 MiMo",
            "mimo",
            "https://api.xiaomimimo.com/v1",
            "",
            &[],
            "mimo-v2.6-flash",
            &["mimo-v2.6-pro", "mimo-v2.6-pro-ultraspeed"],
            false,
            true,
        ),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DockMode {
    SmartPsTop,
    AlwaysOnTop,
    Normal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub profiles: Vec<ProviderProfile>,
    pub active_profile_id: String,
    /// AI 润饰（文本）独立选择的供应商
    #[serde(default)]
    pub active_polish_profile_id: String,
    pub dock_mode: DockMode,
    pub auto_snap_ps: bool,
    pub auto_place_after_gen: bool,
    pub return_focus_to_ps: bool,
    pub capture_max_edge: u32,
    /// 整图捕获原始像素上传体积上限（MB）
    #[serde(default = "default_capture_upload_limit_mb")]
    pub capture_upload_limit_mb: u32,
    /// 手动指定的 Photoshop UXP 用户数据目录（自动探测失败时兜底）
    #[serde(default)]
    pub custom_uxp_dir: String,
    pub default_fit_mode: String,
    pub bridge_port: u16,
    /// 原图与生图结果备份根目录
    #[serde(default)]
    pub backup_dir: String,
    /// 是否保存 P 图捕获的原图
    #[serde(default = "default_true")]
    pub backup_original: bool,
    /// 是否保存 AI 生图图片
    #[serde(default = "default_true")]
    pub save_ai_images: bool,
    /// 仅保留已回贴 PS 的生成图
    #[serde(default)]
    pub keep_placed_only: bool,
    /// 仅保留最近一轮生成的备份图片（清理同原图的旧轮次）
    #[serde(default)]
    pub keep_latest_only: bool,
    /// 已内置预设的版本，用于老配置一次性补充新增内建供应商
    #[serde(default)]
    pub builtin_seed_version: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        let custom_id = "profile-custom-openai".to_string();
        let mut profiles = vec![
                ProviderProfile {
                    id: custom_id.clone(),
                    name: "自定义供应商".to_string(),
                    protocol: ProviderProtocol::OpenAiCompat,
                    preset_tag: "custom".to_string(),
                    base_url: "https://api.example.com/v1".to_string(),
                    api_key: String::new(),
                    default_model: String::new(),
                    image_models: vec![],
                    all_models: vec![],
                    polish_model: String::new(),
                    supports_image: true,
                    supports_text: true,
                },
                ProviderProfile {
                    id: "profile-openai-official".to_string(),
                    name: "OpenAI 官方".to_string(),
                    protocol: ProviderProtocol::OpenAiCompat,
                    preset_tag: "openai".to_string(),
                    base_url: "https://api.openai.com/v1".to_string(),
                    api_key: String::new(),
                    default_model: "gpt-image-1".to_string(),
                    image_models: vec![
                        "gpt-image-1".to_string(),
                        "gpt-image-1-mini".to_string(),
                        "dall-e-3".to_string(),
                    ],
                    all_models: vec![
                        "gpt-image-1".to_string(),
                        "gpt-image-1-mini".to_string(),
                        "dall-e-3".to_string(),
                    ],
                    polish_model: "gpt-4o-mini".to_string(),
                    supports_image: true,
                    supports_text: true,
                },
                ProviderProfile {
                    id: "profile-gemini-official".to_string(),
                    name: "Google Gemini 官方".to_string(),
                    protocol: ProviderProtocol::Gemini,
                    preset_tag: "gemini".to_string(),
                    base_url: "https://generativelanguage.googleapis.com".to_string(),
                    api_key: String::new(),
                    default_model: "gemini-2.5-flash-image-preview".to_string(),
                    image_models: vec![
                        "gemini-2.5-flash-image-preview".to_string(),
                        "gemini-2.0-flash-exp-image-generation".to_string(),
                        "imagen-3.0-generate-002".to_string(),
                    ],
                    all_models: vec![
                        "gemini-2.5-flash-image-preview".to_string(),
                        "gemini-2.0-flash-exp-image-generation".to_string(),
                        "imagen-3.0-generate-002".to_string(),
                    ],
                    polish_model: "gemini-2.0-flash".to_string(),
                    supports_image: true,
                    supports_text: true,
                },
        ];
        profiles.extend(builtin_domestic_profiles());
        Self {
            profiles,
            active_profile_id: custom_id.clone(),
            active_polish_profile_id: custom_id,
            dock_mode: DockMode::SmartPsTop,
            auto_snap_ps: false,
            auto_place_after_gen: true,
            return_focus_to_ps: true,
            capture_max_edge: 1536,
            capture_upload_limit_mb: 128,
            custom_uxp_dir: String::new(),
            default_fit_mode: "selection".to_string(),
            bridge_port: 27182,
            backup_dir: default_backup_dir(),
            backup_original: true,
            save_ai_images: true,
            keep_placed_only: false,
            keep_latest_only: false,
            builtin_seed_version: BUILTIN_SEED_VERSION,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PsDocSnapshot {
    pub has_document: bool,
    pub document_id: Option<i64>,
    pub title: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub resolution: Option<f64>,
    pub has_selection: Option<bool>,
    pub selection_bounds: Option<SelectionBounds>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub connected: bool,
    pub port: u16,
    pub last_seen_ms: Option<i64>,
    pub doc: PsDocSnapshot,
    pub ps_window_found: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedImage {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub doc_width: u32,
    pub doc_height: u32,
    pub bounds: SelectionBounds,
    pub is_selection: bool,
    pub doc_title: String,
    #[serde(default)]
    pub preview_data_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceImageInput {
    pub name: String,
    pub mime: String,
    pub base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationSlot {
    pub profile_id: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateRequest {
    pub profile_id: String,
    pub model: String,
    pub prompt: String,
    pub aspect_ratio: String,
    pub size: String,
    pub resolution_tier: String,
    pub count: u8,
    pub capture_id: Option<String>,
    pub capture_bounds: Option<SelectionBounds>,
    #[serde(default)]
    pub reference_images: Vec<ReferenceImageInput>,
    /// 捕获来源文档/原图名，用于备份文件夹归类
    #[serde(default)]
    pub source_name: Option<String>,
    /// 多张生成时每张独立指定的供应商与模型；为空时全部沿用 profile_id / model
    #[serde(default)]
    pub slots: Vec<GenerationSlot>,
    pub auto_place: bool,
    pub fit_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TaskStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedImage {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub preview_data_url: String,
    /// 缩略图（持久化到历史记录用，避免把整张 PNG 的 base64 写进 history.json）
    #[serde(default)]
    pub thumb_data_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub provider_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationTask {
    pub id: String,
    pub created_at: String,
    pub profile_name: String,
    pub model: String,
    pub prompt: String,
    pub status: TaskStatus,
    pub status_text: String,
    pub error: Option<String>,
    pub results: Vec<GeneratedImage>,
    pub capture_id: Option<String>,
    pub capture_bounds: Option<SelectionBounds>,
    #[serde(default)]
    pub source_name: Option<String>,
    pub fit_mode: String,
    pub placed: bool,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptPreset {
    pub id: String,
    pub title: String,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptHistoryItem {
    pub id: String,
    pub prompt: String,
    pub created_at: String,
    #[serde(default)]
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchModelsResult {
    pub image_models: Vec<String>,
    pub all_models: Vec<String>,
    pub total: usize,
}
