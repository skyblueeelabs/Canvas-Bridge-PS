use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_capture_upload_limit_mb() -> u32 {
    128
}

fn default_auto_cleanup_days() -> u32 {
    30
}

fn default_mask_feather_px() -> u32 {
    8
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
    RunningHub,
    SdWebUi,
    ComfyUi,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProfile {
    pub id: String,
    pub name: String,
    pub protocol: ProviderProtocol,
    pub preset_tag: String,
    pub base_url: String,
    /// 供应商官网 / 控制台 / 计费页链接
    #[serde(default)]
    pub website_url: String,
    pub api_key: String,
    pub default_model: String,
    #[serde(default)]
    pub image_models: Vec<String>,
    #[serde(default)]
    pub all_models: Vec<String>,
    /// 用户手动添加的模型 ID（刷新模型列表时永不删除）
    #[serde(default)]
    pub custom_models: Vec<String>,
    /// CC-Switch 风格：用户勾选启用的生图模型子集
    #[serde(default)]
    pub enabled_image_models: Vec<String>,
    /// CC-Switch 风格：用户勾选启用的对话/润饰模型子集
    #[serde(default)]
    pub enabled_text_models: Vec<String>,
    /// 可选附加授权码 / RunningHub AI App webappId
    #[serde(default)]
    pub auth_code: String,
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

/// 内置供应商预设版本：v8 起切换为 CC-Switch 模板化模式（仅保留用户实际配置/添加的实例，未配置空预设迁入模板库）
pub const BUILTIN_SEED_VERSION: u32 = 8;

const LEGACY_BUILTIN_SEED_IDS: &[&str] = &[
    "profile-custom-openai",
    "profile-openai-official",
    "profile-gemini-official",
    "profile-dashscope",
    "profile-ark",
    "profile-bigmodel",
    "profile-siliconflow",
    "profile-hunyuan",
    "profile-deepseek",
    "profile-moonshot",
    "profile-minimax",
    "profile-longcat",
    "profile-mimo",
    "profile-runninghub",
    "profile-sd-webui",
];

/// 判断某条目是否为旧版本自动塞入、且用户从未配置/改动过的空内置种子（用于 v8 模板化平滑清理）
pub fn is_legacy_unconfigured_seed(
    p: &ProviderProfile,
    active_profile_id: &str,
    active_polish_profile_id: &str,
) -> bool {
    if !LEGACY_BUILTIN_SEED_IDS.contains(&p.id.as_str()) {
        return false;
    }
    if !p.api_key.trim().is_empty() {
        return false;
    }
    if !p.custom_models.is_empty()
        || !p.enabled_image_models.is_empty()
        || !p.enabled_text_models.is_empty()
    {
        return false;
    }
    if p.id == "profile-custom-openai" {
        let base = p.base_url.trim().trim_end_matches('/');
        let name = p.name.trim();
        return (base.is_empty() || base == "https://api.example.com/v1")
            && (name.is_empty() || name == "自定义供应商");
    }
    if p.id == "profile-sd-webui" {
        let base = p.base_url.trim().trim_end_matches('/');
        return p.id != active_profile_id
            && p.id != active_polish_profile_id
            && p.all_models.is_empty()
            && (base.is_empty() || base == "http://127.0.0.1:7860");
    }
    true
}

/// RunningHub OpenAPI v2 真实官方端点列表（前端按此 ID 同步展示中文模型名 + 真实接口路径）
pub const RUNNINGHUB_DEFAULT_MODELS: &[&str] = &[
    "rhart-image-n-pro-official/edit",
    "rhart-image-n-pro-official/text-to-image",
    "rhart-image-n-g31-flash-official/image-to-image",
    "rhart-image-n-g31-flash-official/text-to-image",
    "rhart-image-n-g31-flash/image-to-image",
    "rhart-image-n-g31-flash/text-to-image",
    "rhart-image-v1-official/text-to-image",
    "rhart-image/f-2-dev/edit",
    "rhart-image-g-2-official/image-to-image",
    "rhart-image-g-2-official/text-to-image",
    "qwen-image-edit",
    "seedream-v4",
];

/// 按内置预设标签或已知中转域名返回默认官网 / 控制台链接
pub fn default_website_url_for_preset(preset_tag: &str, base_url: &str) -> Option<&'static str> {
    match preset_tag.trim().to_ascii_lowercase().as_str() {
        "openai" => Some("https://platform.openai.com/settings/organization/billing/overview"),
        "gemini" => Some("https://aistudio.google.com/apikey"),
        "dashscope" => Some("https://bailian.console.aliyun.com/"),
        "ark" => Some("https://console.volcengine.com/ark"),
        "bigmodel" => Some("https://open.bigmodel.cn/usercenter/apikeys"),
        "siliconflow" => Some("https://cloud.siliconflow.cn/account/ak"),
        "hunyuan" => Some("https://console.cloud.tencent.com/hunyuan"),
        "deepseek" => Some("https://platform.deepseek.com/api_keys"),
        "moonshot" => Some("https://platform.moonshot.cn/console/api-keys"),
        "minimax" => {
            Some("https://platform.minimaxi.com/user-center/basic-information/interface-key")
        }
        "longcat" => Some("https://longcat.chat/platform/api_keys"),
        "mimo" => Some("https://platform.xiaomimimo.com/"),
        "runninghub" => Some("https://www.runninghub.cn/console"),
        "antdigital" => Some("https://maas.antdigital.com/"),
        "sdwebui" => Some("http://127.0.0.1:7860"),
        "comfyui" => Some("http://127.0.0.1:8188"),
        _ => {
            let lower = base_url.to_ascii_lowercase();
            if lower.contains("tokeness") {
                Some("https://tokeness.ai")
            } else if lower.contains("antdigital") || lower.contains("antfin") {
                Some("https://maas.antdigital.com/")
            } else {
                None
            }
        }
    }
}

struct PresetSpec<'a> {
    id: &'a str,
    name: &'a str,
    preset_tag: &'a str,
    base_url: &'a str,
    website_url: &'a str,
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
        website_url: spec.website_url.to_string(),
        api_key: String::new(),
        default_model: spec.default_model.to_string(),
        image_models: spec.image_models.iter().map(|s| s.to_string()).collect(),
        all_models,
        custom_models: vec![],
        enabled_image_models: vec![],
        enabled_text_models: vec![],
        auth_code: String::new(),
        polish_model: spec.polish_model.to_string(),
        supports_image: spec.supports_image,
        supports_text: spec.supports_text,
    }
}

/// 国内主流生图 / 大模型供应商（API Key 留空，由用户自行填写）
pub fn builtin_domestic_profiles() -> Vec<ProviderProfile> {
    let rh_models: Vec<String> = RUNNINGHUB_DEFAULT_MODELS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    vec![
        make_preset(PresetSpec {
            id: "profile-dashscope",
            name: "阿里云百炼（通义）",
            preset_tag: "dashscope",
            base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            website_url: "https://bailian.console.aliyun.com/",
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
            website_url: "https://console.volcengine.com/ark",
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
            website_url: "https://open.bigmodel.cn/usercenter/apikeys",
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
            website_url: "https://cloud.siliconflow.cn/account/ak",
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
            website_url: "https://console.cloud.tencent.com/hunyuan",
            default_model: "hunyuan-image",
            image_models: &["hunyuan-image"],
            polish_model: "hunyuan-turbos-latest",
            extra_text_models: &["hunyuan-t1-vision-20250916", "hunyuan-standard"],
            supports_image: true,
            supports_text: true,
        }),
        ProviderProfile {
            id: "profile-runninghub".to_string(),
            name: "RunningHub".to_string(),
            protocol: ProviderProtocol::RunningHub,
            preset_tag: "runninghub".to_string(),
            base_url: "https://www.runninghub.cn".to_string(),
            website_url: "https://www.runninghub.cn/console".to_string(),
            api_key: String::new(),
            default_model: "rhart-image-n-pro-official/edit".to_string(),
            image_models: rh_models.clone(),
            all_models: rh_models,
            custom_models: vec![],
            enabled_image_models: vec![],
            enabled_text_models: vec![],
            auth_code: String::new(),
            polish_model: String::new(),
            supports_image: true,
            supports_text: false,
        },
        ProviderProfile {
            id: "profile-sd-webui".to_string(),
            name: "本地 SD WebUI / Forge".to_string(),
            protocol: ProviderProtocol::SdWebUi,
            preset_tag: "sdwebui".to_string(),
            base_url: "http://127.0.0.1:7860".to_string(),
            website_url: "http://127.0.0.1:7860".to_string(),
            api_key: String::new(),
            default_model: String::new(),
            image_models: vec![],
            all_models: vec![],
            custom_models: vec![],
            enabled_image_models: vec![],
            enabled_text_models: vec![],
            auth_code: String::new(),
            polish_model: String::new(),
            supports_image: true,
            supports_text: false,
        },
        make_preset(PresetSpec {
            id: "profile-deepseek",
            name: "DeepSeek",
            preset_tag: "deepseek",
            base_url: "https://api.deepseek.com/v1",
            website_url: "https://platform.deepseek.com/api_keys",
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
            website_url: "https://platform.moonshot.cn/console/api-keys",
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
            website_url:
                "https://platform.minimaxi.com/user-center/basic-information/interface-key",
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
            website_url: "https://longcat.chat/platform/api_keys",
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
            website_url: "https://platform.xiaomimimo.com/",
            default_model: "",
            image_models: &[],
            polish_model: "mimo-v2.6-flash",
            extra_text_models: &["mimo-v2.6-pro", "mimo-v2.6-pro-ultraspeed"],
            supports_image: false,
            supports_text: true,
        }),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyMode {
    /// 自动跟随 Windows 系统代理（注册表）或环境变量代理
    #[default]
    System,
    /// 强制直连（不走任何代理）
    Direct,
    /// 使用用户手动填写的代理地址（支持 http:// / https:// / socks5://）
    Custom,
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
    /// 可选：保存选区裁剪输入图并与每张 AI 生成图同序号一一对应（默认关闭）
    #[serde(default)]
    pub save_selection_crop: bool,
    /// 可选：Photoshop 选区变化停顿后自动在后台静默预捕获（默认关闭）
    #[serde(default)]
    pub auto_capture_on_selection: bool,
    /// 是否自动清理超过保留天数的旧备份目录（默认开启）
    #[serde(default = "default_true")]
    pub auto_cleanup_enabled: bool,
    /// 自动清理保留天数（默认 30 天，范围 1~3650）
    #[serde(default = "default_auto_cleanup_days")]
    pub auto_cleanup_days: u32,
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
    /// 局部修图/图生图时自动附加防变形、保轮廓与保边缘约束（默认关闭，按需勾选）
    #[serde(default)]
    pub lock_shape_on_edit: bool,
    /// 网络代理模式：system（跟随系统代理）/ direct（直连）/ custom（自定义代理）
    #[serde(default)]
    pub proxy_mode: ProxyMode,
    /// 自定义代理地址（如 http://127.0.0.1:7897 或 socks5://127.0.0.1:7890）
    #[serde(default)]
    pub proxy_url: String,
    /// 默认启动的 Photoshop 路径（支持 .exe / .lnk / .bat / .cmd）
    #[serde(default)]
    pub preferred_ps_path: String,
    /// 用户手动添加的自定义 Photoshop 启动路径列表
    #[serde(default)]
    pub custom_ps_paths: Vec<String>,
    /// 打开本工具时自动启动默认 Photoshop（默认关闭）
    #[serde(default)]
    pub auto_launch_ps: bool,
    /// 选区捕获时向外扩展的上下文留白比例（0~60）
    #[serde(default)]
    pub context_padding_pct: u32,
    /// 回贴选区生成图时自动添加非破坏性图层蒙版（默认开启）
    #[serde(default = "default_true")]
    pub auto_apply_selection_mask: bool,
    /// 图层蒙版羽化像素（0~64）
    #[serde(default = "default_mask_feather_px")]
    pub mask_feather_px: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            profiles: Vec::new(),
            active_profile_id: String::new(),
            active_polish_profile_id: String::new(),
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
            save_selection_crop: false,
            auto_capture_on_selection: false,
            auto_cleanup_enabled: true,
            auto_cleanup_days: default_auto_cleanup_days(),
            builtin_seed_version: BUILTIN_SEED_VERSION,
            auto_check_update: true,
            update_source: default_update_source(),
            skipped_update_version: String::new(),
            last_update_check_at: None,
            favorite_groups: default_favorite_groups(),
            lock_shape_on_edit: false,
            proxy_mode: ProxyMode::System,
            proxy_url: String::new(),
            preferred_ps_path: String::new(),
            custom_ps_paths: Vec::new(),
            auto_launch_ps: false,
            context_padding_pct: 0,
            auto_apply_selection_mask: true,
            mask_feather_px: default_mask_feather_px(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoshopInstallation {
    pub path: String,
    pub label: String,
    pub source: String,
    pub is_portable: bool,
    pub is_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPsResult {
    pub status: String,
    pub path: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelectionBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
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
    /// 原始未扩展选区范围（仅选区捕获时有值）
    #[serde(default)]
    pub selection_bounds: Option<SelectionBounds>,
    /// 本次捕获使用的上下文留白比例
    #[serde(default)]
    pub context_padding_pct: u32,
    /// 捕获时保存的灰度选区蒙版图片 ID
    #[serde(default)]
    pub mask_image_id: Option<String>,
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
pub struct SdLoraSelection {
    pub name: String,
    pub weight: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdLoraItem {
    pub name: String,
    pub alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SdWebUiResources {
    #[serde(default)]
    pub loras: Vec<SdLoraItem>,
    #[serde(default)]
    pub samplers: Vec<String>,
    #[serde(default)]
    pub schedulers: Vec<String>,
    #[serde(default)]
    pub vaes: Vec<String>,
    #[serde(default)]
    pub upscalers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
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
    /// 本地 SD WebUI 图生图重绘幅度 (0.05 ~ 1.0，默认 0.45)
    #[serde(default)]
    pub denoising_strength: Option<f64>,
    /// 本地 SD WebUI 可选反向提示词
    #[serde(default)]
    pub negative_prompt: String,
    /// 本地 SD WebUI 采样步数（默认 24）
    #[serde(default)]
    pub steps: Option<u32>,
    /// 本地 SD WebUI 提示词相关性 CFG Scale（默认 7.0）
    #[serde(default)]
    pub cfg_scale: Option<f64>,
    /// 本地 SD WebUI LoRA 挂载列表（name + weight）
    #[serde(default)]
    pub sd_loras: Vec<SdLoraSelection>,
    /// 本地 SD WebUI 采样器（如 DPM++ 2M / Euler a）
    #[serde(default)]
    pub sd_sampler: String,
    /// 本地 SD WebUI 调度器（如 Automatic / Karras / SGM Uniform）
    #[serde(default)]
    pub sd_scheduler: String,
    /// 本地 SD WebUI 随机种子（-1 表示随机）
    #[serde(default)]
    pub sd_seed: Option<i64>,
    /// 本地 SD WebUI CLIP 跳过层（1~12，二次元模型常用 2）
    #[serde(default)]
    pub sd_clip_skip: Option<u32>,
    /// 本地 SD WebUI VAE 覆盖（空或 Automatic 不覆盖）
    #[serde(default)]
    pub sd_vae: String,
    /// 本地 SD WebUI 图生图缩放模式（0=拉伸对齐, 1=裁剪缩放, 2=缩放填充）
    #[serde(default)]
    pub sd_resize_mode: Option<u32>,
    /// 本地 SD WebUI 文生图高清修复 Hires.fix 开关
    #[serde(default)]
    pub sd_hires_fix: bool,
    /// 本地 SD WebUI 高清修复倍率（默认 1.5）
    #[serde(default)]
    pub sd_hires_scale: Option<f64>,
    /// 本地 SD WebUI 高清修复放大算法（如 Latent / R-ESRGAN 4x+）
    #[serde(default)]
    pub sd_hires_upscaler: String,
    /// 本地 SD WebUI 高清修复重绘幅度（默认 0.45）
    #[serde(default)]
    pub sd_hires_denoising: Option<f64>,
    /// 本地 ComfyUI 指定工作流 ID（为空时优先按 model 字段匹配工作流 ID）
    #[serde(default)]
    pub comfy_workflow_id: Option<String>,
    /// 本地 ComfyUI 主模型覆盖（Checkpoint 或 UNet，按当前工作流节点类型绑定）
    #[serde(default)]
    pub comfy_model_override: Option<String>,
    /// 原始未扩展选区范围（用于回贴时精确定位蒙版/选区）
    #[serde(default)]
    pub selection_bounds: Option<SelectionBounds>,
    /// 选区蒙版图片 ID
    #[serde(default)]
    pub mask_image_id: Option<String>,
    /// 回贴时是否启用选区蒙版（None 时按设置自动判断）
    #[serde(default)]
    pub apply_mask: Option<bool>,
    /// 蒙版羽化像素（0~64）
    #[serde(default)]
    pub mask_feather_px: Option<u32>,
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
    pub selection_bounds: Option<SelectionBounds>,
    #[serde(default)]
    pub mask_image_id: Option<String>,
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
    #[serde(default)]
    pub placed_layer_id: Option<i64>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupCleanupResult {
    pub removed_folders: usize,
    pub removed_files: usize,
    pub freed_bytes: u64,
    pub skipped_favorite_folders: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderBalance {
    pub supported: bool,
    pub summary: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComfyNodeFieldRef {
    pub node_id: String,
    pub field: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComfyWorkflowMapping {
    #[serde(default)]
    pub positive_prompt: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub negative_prompt: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub input_image: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub reference_image: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub mask_image: Option<ComfyNodeFieldRef>,
    /// Allows the runtime to append additional ReferenceLatent inputs to the main conditioning chain.
    #[serde(default)]
    pub supports_multi_reference: bool,
    /// Sampler selection input on the primary output-connected sampling chain.
    #[serde(default)]
    pub sampler: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub seed: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub steps: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub cfg: Option<ComfyNodeFieldRef>,
    /// Absent for context editing graphs that pass source images through ReferenceLatent.
    #[serde(default)]
    pub denoise: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub width: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub height: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub output_node_id: Option<String>,
    /// 模型加载器绑定，保存节点 ID 与输入字段，便于运行时自动覆盖/检查。
    #[serde(default)]
    pub checkpoint: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub unet: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub vae: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub clip1: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub clip2: Option<ComfyNodeFieldRef>,
    /// 当前主采样链路选择的模型节点与类型（checkpoint / unet）。
    #[serde(default)]
    pub primary_model: Option<ComfyNodeFieldRef>,
    #[serde(default)]
    pub primary_model_type: Option<String>,
    /// 工作流内全部独立模型文件加载器，用于完整依赖体检。
    #[serde(default)]
    pub model_loaders: Vec<ComfyModelLoaderRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComfyModelLoaderRef {
    pub node_id: String,
    pub class_type: String,
    pub field: String,
    pub model_type: String,
    pub model_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComfyModelCatalog {
    pub checkpoints: Vec<String>,
    pub unets: Vec<String>,
    pub vaes: Vec<String>,
    pub clips: Vec<String>,
    pub samplers: Vec<String>,
    pub schedulers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyWorkflowFieldInfo {
    pub name: String,
    pub value_type: String,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyWorkflowNodeSummary {
    pub node_id: String,
    pub class_type: String,
    pub title: String,
    pub fields: Vec<ComfyWorkflowFieldInfo>,
    pub is_output: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyWorkflowItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub updated_at: String,
    pub workflow_json: serde_json::Value,
    #[serde(default)]
    pub mapping: ComfyWorkflowMapping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyWorkflowInspectResult {
    pub node_count: usize,
    pub nodes: Vec<ComfyWorkflowNodeSummary>,
    pub detected_mapping: ComfyWorkflowMapping,
    pub normalized_json: serde_json::Value,
    #[serde(default)]
    pub suggested_name: Option<String>,
}
