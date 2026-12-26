use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_capture_upload_limit_mb() -> u32 {
    128
}

pub const DEFAULT_FAVORITE_GROUP: &str = "默认收藏";

fn default_favorite_groups() -> Vec<String> {
    vec![DEFAULT_FAVORITE_GROUP.to_string()]
}

fn default_update_source() -> String {
    "auto".to_string()
}

pub fn default_backup_dir() -> String {
    crate::storage::default_images_root()
        .to_string_lossy()
        .to_string()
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

struct PresetSpec<'a> {
    id: &'a str,
    name: &'a str,
    preset_tag: &'a str,
    base_url: &'a str,
    default_model: &'a str,
    image_models: &'a [&'a str],
    polish_model: &'a str,
    extra_text_models: &'a [&'a str],
    supports_image: bool,
    supports_text: bool,
}

fn make_preset(spec: PresetSpec<'_>) -> ProviderProfile {
    let mut all_models: Vec<String> = Vec::new();
    for m in spec
        .image_models
        .iter()
        .chain([spec.polish_model].iter())
        .chain(spec.extra_text_models.iter())
    {
        if !m.is_empty() && !all_models.iter().any(|x| x == m) {
            all_models.push((*m).to_string());
        }
    }
    ProviderProfile {
        id: spec.id.to_string(),
        name: spec.name.to_string(),
        protocol: ProviderProtocol::OpenAiCompat,
        preset_tag: spec.preset_tag.to_string(),
        base_url: spec.base_url.to_string(),
        api_key: String::new(),
        default_model: spec.default_model.to_string(),
        image_models: spec.image_models.iter().map(|s| s.to_string()).collect(),
        all_models,
        polish_model: spec.polish_model.to_string(),
        supports_image: spec.supports_image,
        supports_text: spec.supports_text,
    }
}

/// 国内主流生图 / 大模型供应商（API Key 留空，由用户自行填写）
pub fn builtin_domestic_profiles() -> Vec<ProviderProfile> {
    vec![
        make_preset(PresetSpec {
            id: "profile-dashscope",
            name: "阿里云百炼（通义）",
            preset_tag: "dashscope",
            base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            default_model: "qwen-image-3.0-pro",
            image_models: &[
                "qwen-image-3.0-pro",
                "qwen-image-3.0",
                "wan2.7-image-pro",
                "wan2.7-image",
            ],
            polish_model: "qwen3.7-plus",
            extra_text_models: &["qwen4-max", "qwen3.7-plus"],
            supports_image: true,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-ark",
            name: "火山方舟（豆包）",
            preset_tag: "ark",
            base_url: "https://ark.cn-beijing.volces.com/api/v3",
            default_model: "doubao-seedream-5-0-pro-260628",
            image_models: &[
                "doubao-seedream-5-0-pro-260628",
                "doubao-seedream-5.0-flash",
                "doubao-seededit-3-0-i2i-250628",
            ],
            polish_model: "doubao-seed-evolving",
            extra_text_models: &["doubao-seed-1-6-250615"],
            supports_image: true,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-bigmodel",
            name: "智谱 BigModel",
            preset_tag: "bigmodel",
            base_url: "https://open.bigmodel.cn/api/paas/v4",
            default_model: "GLM-Image",
            image_models: &["GLM-Image", "cogview-4-250304", "cogview-3-flash"],
            polish_model: "GLM-5.3-Flash",
            extra_text_models: &["GLM-5.4", "glm-4-flash"],
            supports_image: true,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-siliconflow",
            name: "硅基流动 SiliconFlow",
            preset_tag: "siliconflow",
            base_url: "https://api.siliconflow.cn/v1",
            default_model: "Qwen/Qwen-Image",
            image_models: &[
                "Qwen/Qwen-Image",
                "Qwen/Qwen-Image-Edit-2509",
                "black-forest-labs/FLUX-1.1-pro",
                "black-forest-labs/FLUX.1-Kontext-pro",
            ],
            polish_model: "Qwen/Qwen3-8B",
            extra_text_models: &["deepseek-ai/DeepSeek-V3", "zai-org/GLM-5.3"],
            supports_image: true,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-hunyuan",
            name: "腾讯混元",
            preset_tag: "hunyuan",
            base_url: "https://api.hunyuan.cloud.tencent.com/v1",
            default_model: "hunyuan-image",
            image_models: &["hunyuan-image"],
            polish_model: "hunyuan-turbos-latest",
            extra_text_models: &["hunyuan-t1-vision-20250916", "hunyuan-standard"],
            supports_image: true,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-deepseek",
            name: "DeepSeek",
            preset_tag: "deepseek",
            base_url: "https://api.deepseek.com/v1",
            default_model: "",
            image_models: &[],
            polish_model: "deepseek-flash",
            extra_text_models: &["deepseek-v4-pro"],
            supports_image: false,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-moonshot",
            name: "月之暗面 Kimi",
            preset_tag: "moonshot",
            base_url: "https://api.moonshot.cn/v1",
            default_model: "",
            image_models: &[],
            polish_model: "kimi-k3.1-pro",
            extra_text_models: &["kimi-k3", "kimi-k2.7-code", "moonshot-v1-8k"],
            supports_image: false,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-minimax",
            name: "MiniMax",
            preset_tag: "minimax",
            base_url: "https://api.minimax.chat/v1",
            default_model: "",
            image_models: &[],
            polish_model: "MiniMax-M4",
            extra_text_models: &["MiniMax-M3.1-Flash", "MiniMax-M2.5"],
            supports_image: false,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-longcat",
            name: "美团 LongCat",
            preset_tag: "longcat",
            base_url: "https://api.longcat.chat/openai/v1",
            default_model: "",
            image_models: &[],
            polish_model: "LongCat-2.6-Flash-Preview",
            extra_text_models: &["LongCat-2.5", "LongCat-Flash-Thinking-2601"],
            supports_image: false,
            supports_text: true,
        }),
        make_preset(PresetSpec {
            id: "profile-mimo",
            name: "小米 MiMo",
            preset_tag: "mimo",
            base_url: "https://api.xiaomimimo.com/v1",
            default_model: "",
            image_models: &[],
            polish_model: "mimo-v2.6-flash",
            extra_text_models: &["mimo-v2.6-pro", "mimo-v2.6-pro-ultraspeed"],
            supports_image: false,
            supports_text: true,
        }),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DockMode {
    SmartPsTop,
    AlwaysOnTop,
    Normal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FollowAnchor {
    /// 窗口左上角相对 PS 客户/窗口区域的水平比例 (our_x - ps_left) / ps_width
    pub rx: f64,
    /// 窗口左上角相对 PS 窗口区域的垂直比例 (our_y - ps_top) / ps_height
    pub ry: f64,
    /// 窗口宽度相对 PS 窗口宽度的比例 our_width / ps_width
    pub rw: f64,
    /// 窗口高度相对 PS 窗口高度的比例 our_height / ps_height
    pub rh: f64,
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
    /// 按当前相对比例锁定跟随 PS 移动/缩放（不强行贴右边缘）
    #[serde(default)]
    pub follow_ps_anchor: bool,
    /// 锁定跟随 PS 时记录的相对位置与尺寸比例
    #[serde(default)]
    pub follow_anchor: Option<FollowAnchor>,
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
    /// 启动时自动检查更新
    #[serde(default = "default_true")]
    pub auto_check_update: bool,
    /// 更新源：auto（Gitee 优先 → GitHub）/ gitee / github
    #[serde(default = "default_update_source")]
    pub update_source: String,
    /// 用户主动跳过的版本号
    #[serde(default)]
    pub skipped_update_version: String,
    /// 上次检查更新的 ISO 时间戳
    #[serde(default)]
    pub last_update_check_at: Option<String>,
    /// 历史记录收藏分组列表（默认含「默认收藏」）
    #[serde(default = "default_favorite_groups")]
    pub favorite_groups: Vec<String>,
    /// 局部修图/图生图时自动附加防变形、保轮廓与保边缘约束
    #[serde(default = "default_true")]
    pub lock_shape_on_edit: bool,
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
            follow_ps_anchor: false,
            follow_anchor: None,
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
            auto_check_update: true,
            update_source: default_update_source(),
            skipped_update_version: String::new(),
            last_update_check_at: None,
            favorite_groups: default_favorite_groups(),
            lock_shape_on_edit: true,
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
    #[serde(default)]
    pub bind_error: Option<String>,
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
    pub doc_id: Option<i64>,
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
    /// 捕获来源的 PS 文档 ID，用于回贴防贴错文档
    #[serde(default)]
    pub capture_doc_id: Option<i64>,
    /// 多张生成时每张独立指定的供应商与模型；为空时全部沿用 profile_id / model
    #[serde(default)]
    pub slots: Vec<GenerationSlot>,
    pub auto_place: bool,
    pub fit_mode: String,
    /// 图生图/选区修图时自动附加锁形保边约束（仅对发给上游模型的提示词生效）
    #[serde(default)]
    pub lock_shape: bool,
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
    pub capture_doc_id: Option<i64>,
    #[serde(default)]
    pub source_name: Option<String>,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub slots: Vec<GenerationSlot>,
    #[serde(default)]
    pub aspect_ratio: String,
    #[serde(default)]
    pub resolution_tier: String,
    #[serde(default)]
    pub count: u8,
    #[serde(default)]
    pub auto_place: bool,
    pub fit_mode: String,
    pub placed: bool,
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub favorite_group: String,
}

/// 可跨设备迁移的便携 API 配置文件结构
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiConfigExport {
    pub schema_version: u32,
    pub app: String,
    pub exported_at: String,
    #[serde(default)]
    pub active_profile_id: String,
    #[serde(default)]
    pub active_polish_profile_id: String,
    pub profiles: Vec<ProviderProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiConfigImportResult {
    pub settings: AppSettings,
    pub total_in_file: usize,
    pub updated_count: usize,
    pub added_count: usize,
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
