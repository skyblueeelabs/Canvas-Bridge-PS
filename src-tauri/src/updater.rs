//! 多源应用内更新检查（支持运行时切换：自动 / Gitee 国内镜像 / GitHub）。
//!
//! 源码仓可保持 Private；发版产物仅发布到独立的 Public Releases-only 仓库：
//! - Gitee 国内镜像：`https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/raw/update/latest-cn.json`
//! - GitHub 官方源：`https://github.com/skyblueeelabs/Canvas-Bridge-PS-Releases/releases/latest/download/latest.json`

use std::time::Duration;

use tauri::{Manager, ResourceId, Webview};
use tauri_plugin_updater::UpdaterExt;
use url::Url;

pub const GITEE_MANIFEST_URL: &str =
    "https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/raw/update/latest-cn.json";
pub const GITHUB_MANIFEST_URL: &str =
    "https://github.com/skyblueeelabs/Canvas-Bridge-PS-Releases/releases/latest/download/latest.json";

const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSource {
    /// Gitee 国内镜像优先，失败自动回退 GitHub（默认）
    Auto,
    /// 仅使用 Gitee 国内镜像
    Gitee,
    /// 仅使用 GitHub Releases
    Github,
}

impl UpdateSource {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "gitee" => Self::Gitee,
            "github" => Self::Github,
            _ => Self::Auto,
        }
    }

    pub fn endpoints(self) -> Vec<&'static str> {
        match self {
            Self::Auto => vec![GITEE_MANIFEST_URL, GITHUB_MANIFEST_URL],
            Self::Gitee => vec![GITEE_MANIFEST_URL],
            Self::Github => vec![GITHUB_MANIFEST_URL],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动（Gitee 优先 → GitHub）",
            Self::Gitee => "Gitee 国内镜像",
            Self::Github => "GitHub",
        }
    }
}

/// 与 `tauri-plugin-updater` 保持一致的元数据结构，前端可直接 `new Update(meta)` 接管下载、验签与安装
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateMetadata {
    pub current_version: String,
    pub version: String,
    pub date: Option<String>,
    pub body: Option<String>,
    pub raw_json: serde_json::Value,
    pub rid: ResourceId,
}

pub async fn check(
    webview: Webview,
    source: UpdateSource,
) -> Result<Option<UpdateMetadata>, String> {
    let endpoints = source
        .endpoints()
        .into_iter()
        .map(|u| Url::parse(u).map_err(|e| format!("更新源地址无效：{e}")))
        .collect::<Result<Vec<_>, _>>()?;

    let updater = webview
        .updater_builder()
        .endpoints(endpoints)
        .map_err(|e| format!("更新源配置无效：{e}"))?
        .timeout(CHECK_TIMEOUT)
        .build()
        .map_err(|e| format!("初始化更新检查失败：{e}"))?;

    let update = updater.check().await.map_err(|e| e.to_string())?;
    let Some(update) = update else {
        return Ok(None);
    };

    let date = update
        .date
        .as_ref()
        .and_then(|value| value.format(&time::format_description::well_known::Rfc3339).ok());

    let metadata = UpdateMetadata {
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        date,
        body: update.body.clone(),
        raw_json: update.raw_json.clone(),
        rid: webview.resources_table().add(update),
    };
    Ok(Some(metadata))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_update_source_parse_and_endpoints() {
        assert_eq!(UpdateSource::parse("auto"), UpdateSource::Auto);
        assert_eq!(UpdateSource::parse(" GITEE "), UpdateSource::Gitee);
        assert_eq!(UpdateSource::parse("github"), UpdateSource::Github);
        assert_eq!(UpdateSource::parse(""), UpdateSource::Auto);
        assert_eq!(
            UpdateSource::Auto.endpoints(),
            vec![GITEE_MANIFEST_URL, GITHUB_MANIFEST_URL]
        );
        assert_eq!(UpdateSource::Gitee.endpoints(), vec![GITEE_MANIFEST_URL]);
        assert_eq!(UpdateSource::Github.endpoints(), vec![GITHUB_MANIFEST_URL]);
    }
}
