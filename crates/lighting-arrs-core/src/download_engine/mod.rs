pub mod qbittorrent;

use std::path::PathBuf;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::state::LightingConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadEngineKind {
    #[default]
    Qbittorrent,
}

#[derive(Debug, Clone)]
pub struct ServiceLaunchSpec {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub work_dir: PathBuf,
    pub env_overrides: Vec<(String, String)>,
}

#[async_trait]
pub trait DownloadEngine: Send + Sync {
    #[allow(dead_code)]
    fn kind(&self) -> DownloadEngineKind;
    fn launch_spec(&self, cfg: &LightingConfig) -> ServiceLaunchSpec;
    fn preflight_warnings(&self, cfg: &LightingConfig) -> Vec<String>;
    async fn graceful_shutdown(
        &self,
        http: &reqwest::Client,
        cfg: &LightingConfig,
    ) -> Result<(), String>;
}

pub fn create_download_engine(kind: DownloadEngineKind) -> Box<dyn DownloadEngine> {
    match kind {
        DownloadEngineKind::Qbittorrent => Box::new(qbittorrent::QbittorrentSidecar),
    }
}
