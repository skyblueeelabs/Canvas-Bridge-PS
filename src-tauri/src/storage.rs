use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use base64::Engine;

use crate::models::{AppSettings, GenerationTask, PromptPreset};

#[derive(Clone)]
pub struct AppStorage {
    root: PathBuf,
    images_dir: PathBuf,
}

impl AppStorage {
    pub fn new() -> Result<Self> {
        let base = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("CanvasBridgePS");
        let images_dir = base.join("images");
        fs::create_dir_all(&images_dir)
            .with_context(|| format!("Failed to create storage directory {:?}", images_dir))?;
        Ok(Self {
            root: base,
            images_dir,
        })
    }

    fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    fn presets_path(&self) -> PathBuf {
        self.root.join("presets.json")
    }

    fn history_path(&self) -> PathBuf {
        self.root.join("history.json")
    }

    pub fn image_path(&self, id: &str) -> PathBuf {
        let safe: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        self.images_dir.join(format!("{}.png", safe))
    }

    pub fn load_settings(&self) -> AppSettings {
        let path = self.settings_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
                if !parsed.profiles.is_empty() {
                    return parsed;
                }
            }
        }
        let defaults = AppSettings::default();
        let _ = self.save_settings(&defaults);
        defaults
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let json = serde_json::to_string_pretty(settings)?;
        fs::write(self.settings_path(), json)?;
        Ok(())
    }

    pub fn load_presets(&self) -> Vec<PromptPreset> {
        if let Ok(raw) = fs::read_to_string(self.presets_path()) {
            if let Ok(list) = serde_json::from_str::<Vec<PromptPreset>>(&raw) {
                return list;
            }
        }
        vec![
            PromptPreset {
                id: "preset-relight".to_string(),
                title: "自然融合补全".to_string(),
                prompt: "保持原图构图、光影方向与色彩氛围自然一致，高清摄影质感，边缘无接缝过渡".to_string(),
            },
            PromptPreset {
                id: "preset-studio".to_string(),
                title: "商业棚拍精修".to_string(),
                prompt: "高端商业产品摄影光影，柔和主光与轮廓高光，干净细节质感，8k 超清".to_string(),
            },
        ]
    }

    pub fn save_presets(&self, presets: &[PromptPreset]) -> Result<()> {
        let json = serde_json::to_string_pretty(presets)?;
        fs::write(self.presets_path(), json)?;
        Ok(())
    }

    pub fn load_history(&self) -> Vec<GenerationTask> {
        if let Ok(raw) = fs::read_to_string(self.history_path()) {
            if let Ok(mut list) = serde_json::from_str::<Vec<GenerationTask>>(&raw) {
                // Rehydrate small previews if missing or keep up to 40 items
                list.truncate(40);
                return list;
            }
        }
        vec![]
    }

    pub fn save_history(&self, tasks: &[GenerationTask]) -> Result<()> {
        let capped: Vec<GenerationTask> = tasks.iter().take(40).cloned().collect();
        let json = serde_json::to_string_pretty(&capped)?;
        fs::write(self.history_path(), json)?;
        Ok(())
    }

    pub fn save_png(&self, id: &str, bytes: &[u8]) -> Result<PathBuf> {
        let p = self.image_path(id);
        fs::write(&p, bytes)?;
        Ok(p)
    }

    pub fn read_png(&self, id: &str) -> Result<Vec<u8>> {
        let p = self.image_path(id);
        let bytes = fs::read(&p).with_context(|| format!("Image not found: {:?}", p))?;
        Ok(bytes)
    }

    pub fn make_preview_data_url(png_bytes: &[u8]) -> String {
        let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
        format!("data:image/png;base64,{}", b64)
    }
}
