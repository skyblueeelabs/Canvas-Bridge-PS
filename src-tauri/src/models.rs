use serde::{Deserialize, Serialize};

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
    pub dock_mode: DockMode,
    pub auto_snap_ps: bool,
    pub auto_place_after_gen: bool,
    pub return_focus_to_ps: bool,
    pub capture_max_edge: u32,
    pub default_fit_mode: String,
    pub bridge_port: u16,
}

impl Default for AppSettings {
    fn default() -> Self {
        let custom_id = "profile-custom-openai".to_string();
        Self {
            profiles: vec![
                ProviderProfile {
                    id: custom_id.clone(),
                    name: "自定义中转 (OpenAI 兼容)".to_string(),
                    protocol: ProviderProtocol::OpenAiCompat,
                    preset_tag: "custom".to_string(),
                    base_url: "https://api.example.com/v1".to_string(),
                    api_key: String::new(),
                    default_model: String::new(),
                    image_models: vec![],
                    all_models: vec![],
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
                },
            ],
            active_profile_id: custom_id,
            dock_mode: DockMode::SmartPsTop,
            auto_snap_ps: false,
            auto_place_after_gen: true,
            return_focus_to_ps: true,
            capture_max_edge: 1536,
            default_fit_mode: "selection".to_string(),
            bridge_port: 27182,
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
pub struct FetchModelsResult {
    pub image_models: Vec<String>,
    pub all_models: Vec<String>,
    pub total: usize,
}
