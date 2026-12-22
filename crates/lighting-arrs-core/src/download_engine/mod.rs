pub mod embedded_rqbit;
pub mod importer;
pub mod qbittorrent;

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::arr_bridge::{DownloadDeckSnapshot, TorrentDetailSnapshot};
use crate::download_engine::embedded_rqbit::EmbeddedRqbitBackend;
use crate::download_engine::qbittorrent::QbittorrentBackend;
use crate::net_tuner::NetworkAdapterInfo;
use crate::state::{LightingConfig, LogStream, ServiceState};

/// Callback for forwarding embedded engine lifecycle events into the SSE log ring buffer.
pub type EngineLogSink = Arc<dyn Fn(LogStream, String) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadEngineKind {
    Qbittorrent,
    #[default]
    EmbeddedRqbit,
}

#[derive(Debug, Clone)]
pub enum AddSource {
    Magnet(String),
    TorrentBytes(Vec<u8>),
    HttpUrl(String),
}

#[derive(Debug, Clone)]
pub struct ServiceLaunchSpec {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub work_dir: PathBuf,
    pub env_overrides: Vec<(String, String)>,
}

/// Sidecar process launcher abstraction (used by `Supervisor` for external sidecars like qBittorrent).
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

/// Unified download backend interface implemented by both `EmbeddedRqbitBackend` and `QbittorrentBackend`.
#[async_trait]
pub trait DownloadBackend: Send + Sync {
    fn kind(&self) -> DownloadEngineKind;

    async fn snapshot(&self, cfg: &LightingConfig) -> DownloadDeckSnapshot;

    async fn add_task(
        &self,
        cfg: &LightingConfig,
        source: AddSource,
        title: &str,
        category: &str,
    ) -> Result<String, String>;

    async fn set_paused(
        &self,
        cfg: &LightingConfig,
        hashes: &str,
        paused: bool,
    ) -> Result<(), String>;

    async fn delete_task(
        &self,
        cfg: &LightingConfig,
        hash: &str,
        delete_files: bool,
    ) -> Result<(), String>;

    async fn apply_upload_limit(&self, cfg: &LightingConfig) -> Result<(), String>;

    async fn bind_interface(
        &self,
        cfg: &LightingConfig,
        adapter: &NetworkAdapterInfo,
    ) -> Result<String, String>;

    async fn wake(&self, cfg: &LightingConfig) -> Result<(), String>;

    async fn sleep(&self, cfg: &LightingConfig) -> Result<(), String>;

    async fn runtime_state(&self) -> ServiceState;

    async fn torrent_detail(
        &self,
        _cfg: &LightingConfig,
        _hash: &str,
    ) -> Result<TorrentDetailSnapshot, String> {
        Err("当前下载引擎不支持单任务详情面板".to_string())
    }

    async fn update_torrent_files(
        &self,
        _cfg: &LightingConfig,
        _hash: &str,
        _only_files: Vec<usize>,
    ) -> Result<(), String> {
        Err("当前下载引擎不支持选择性文件勾选".to_string())
    }
}

/// No-op sidecar descriptor used when `Supervisor` checks preflight warnings for `EmbeddedRqbit`.
struct EmbeddedSidecarNoop;

#[async_trait]
impl DownloadEngine for EmbeddedSidecarNoop {
    fn kind(&self) -> DownloadEngineKind {
        DownloadEngineKind::EmbeddedRqbit
    }

    fn launch_spec(&self, cfg: &LightingConfig) -> ServiceLaunchSpec {
        ServiceLaunchSpec {
            exe: PathBuf::new(),
            args: Vec::new(),
            work_dir: cfg.install_dir.clone(),
            env_overrides: Vec::new(),
        }
    }

    fn preflight_warnings(&self, _cfg: &LightingConfig) -> Vec<String> {
        // librqbit uses async file I/O with no libtorrent mmap bloat.
        Vec::new()
    }

    async fn graceful_shutdown(
        &self,
        _http: &reqwest::Client,
        _cfg: &LightingConfig,
    ) -> Result<(), String> {
        Ok(())
    }
}

pub fn create_download_engine(kind: DownloadEngineKind) -> Box<dyn DownloadEngine> {
    match kind {
        DownloadEngineKind::Qbittorrent => Box::new(qbittorrent::QbittorrentSidecar),
        DownloadEngineKind::EmbeddedRqbit => Box::new(EmbeddedSidecarNoop),
    }
}

/// Holds both backends and routes operations dynamically according to `cfg.download_engine`.
pub struct DownloadBackendManager {
    embedded: Arc<EmbeddedRqbitBackend>,
    qbittorrent: Arc<QbittorrentBackend>,
}

impl DownloadBackendManager {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            embedded: Arc::new(EmbeddedRqbitBackend::new()),
            qbittorrent: Arc::new(QbittorrentBackend::new(http)),
        }
    }

    pub fn embedded(&self) -> &Arc<EmbeddedRqbitBackend> {
        &self.embedded
    }

    pub async fn set_log_sink(&self, sink: EngineLogSink) {
        self.embedded.set_log_sink(sink).await;
    }

    pub fn backend_for(&self, kind: DownloadEngineKind) -> Arc<dyn DownloadBackend> {
        match kind {
            DownloadEngineKind::EmbeddedRqbit => Arc::new(Arc::clone(&self.embedded)),
            DownloadEngineKind::Qbittorrent => {
                Arc::clone(&self.qbittorrent) as Arc<dyn DownloadBackend>
            }
        }
    }

    pub async fn snapshot(&self, cfg: &LightingConfig) -> DownloadDeckSnapshot {
        self.backend_for(cfg.download_engine).snapshot(cfg).await
    }

    pub async fn add_task(
        &self,
        cfg: &LightingConfig,
        source: AddSource,
        title: &str,
        category: &str,
    ) -> Result<String, String> {
        self.backend_for(cfg.download_engine)
            .add_task(cfg, source, title, category)
            .await
    }

    pub async fn set_paused(
        &self,
        cfg: &LightingConfig,
        hashes: &str,
        paused: bool,
    ) -> Result<(), String> {
        self.backend_for(cfg.download_engine)
            .set_paused(cfg, hashes, paused)
            .await
    }

    pub async fn delete_task(
        &self,
        cfg: &LightingConfig,
        hash: &str,
        delete_files: bool,
    ) -> Result<(), String> {
        self.backend_for(cfg.download_engine)
            .delete_task(cfg, hash, delete_files)
            .await
    }

    pub async fn apply_upload_limit(&self, cfg: &LightingConfig) -> Result<(), String> {
        self.backend_for(cfg.download_engine)
            .apply_upload_limit(cfg)
            .await
    }

    pub async fn bind_interface(
        &self,
        cfg: &LightingConfig,
        adapter: &NetworkAdapterInfo,
    ) -> Result<String, String> {
        self.backend_for(cfg.download_engine)
            .bind_interface(cfg, adapter)
            .await
    }

    pub async fn wake(&self, cfg: &LightingConfig) -> Result<(), String> {
        self.backend_for(cfg.download_engine).wake(cfg).await
    }

    pub async fn sleep(&self, cfg: &LightingConfig) -> Result<(), String> {
        self.backend_for(cfg.download_engine).sleep(cfg).await
    }

    pub async fn stop_embedded(&self) -> Result<(), String> {
        self.embedded.stop().await
    }

    pub async fn restart_embedded(&self, cfg: &LightingConfig) -> Result<(), String> {
        self.embedded.restart(cfg).await
    }

    pub async fn embedded_runtime_state(&self) -> ServiceState {
        self.embedded.runtime_state().await
    }

    pub async fn embedded_active_nic(&self) -> Option<String> {
        self.embedded.active_bound_nic().await
    }

    pub async fn torrent_detail(
        &self,
        cfg: &LightingConfig,
        hash: &str,
    ) -> Result<TorrentDetailSnapshot, String> {
        self.backend_for(cfg.download_engine)
            .torrent_detail(cfg, hash)
            .await
    }

    pub async fn update_torrent_files(
        &self,
        cfg: &LightingConfig,
        hash: &str,
        only_files: Vec<usize>,
    ) -> Result<(), String> {
        self.backend_for(cfg.download_engine)
            .update_torrent_files(cfg, hash, only_files)
            .await
    }
}
