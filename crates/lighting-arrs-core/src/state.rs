use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::download_engine::DownloadEngineKind;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Failed to parse JSON at {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("Install directory does not exist: {0}")]
    MissingInstallDir(PathBuf),
}

/// Core 2-engine service set: Prowlarr (indexer) + qBittorrent (downloader).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceId {
    Qbittorrent,
    Prowlarr,
}

impl ServiceId {
    pub const ALL: [ServiceId; 2] = [ServiceId::Qbittorrent, ServiceId::Prowlarr];

    pub fn display_name(self) -> &'static str {
        match self {
            ServiceId::Qbittorrent => "qBittorrent",
            ServiceId::Prowlarr => "Prowlarr",
        }
    }

    pub fn display_name_for(self, engine: DownloadEngineKind) -> &'static str {
        match (self, engine) {
            (ServiceId::Qbittorrent, DownloadEngineKind::EmbeddedRqbit) => "内置 BT 引擎",
            (ServiceId::Qbittorrent, DownloadEngineKind::Qbittorrent) => "qBittorrent",
            (ServiceId::Prowlarr, _) => "Prowlarr",
        }
    }

    pub fn as_completion_key(self) -> usize {
        match self {
            ServiceId::Qbittorrent => 1,
            ServiceId::Prowlarr => 2,
        }
    }

    pub fn from_completion_key(key: usize) -> Option<Self> {
        match key {
            1 => Some(ServiceId::Qbittorrent),
            2 => Some(ServiceId::Prowlarr),
            _ => None,
        }
    }

    pub fn from_target_str(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "qbittorrent" | "qb" => Some(ServiceId::Qbittorrent),
            "prowlarr" => Some(ServiceId::Prowlarr),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ServiceState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Sleeping,
    Crashed {
        exit_code: Option<u32>,
        restarts: u32,
        next_retry_ms: Option<u64>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStatus {
    pub id: ServiceId,
    pub name: String,
    pub enabled: bool,
    pub port: u16,
    pub state: ServiceState,
    pub pid: Option<u32>,
    pub uptime_secs: Option<u64>,
    pub restarts: u32,
    pub webui_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackSnapshot {
    pub install_dir: Option<String>,
    pub install_dir_valid: bool,
    pub prowlarr_installed: bool,
    pub qb_installed: bool,
    pub qb_ini_ready: bool,
    pub qb_bound_nic: Option<String>,
    pub recommended_nic: Option<String>,
    pub config_version: Option<String>,
    pub autostart_enabled: bool,
    pub media_server_name: String,
    pub media_server_online: bool,
    pub media_server_url: String,
    pub ui_port: u16,
    pub idle_sleep_mins: u64,
    pub has_tmdb_key: bool,
    #[serde(default)]
    pub has_jellyfin_key: bool,
    #[serde(default)]
    pub download_engine: DownloadEngineKind,
    pub movies_dir: String,
    pub tv_dir: String,
    #[serde(rename = "uploadLimitKB")]
    pub upload_limit_kb: u32,
    #[serde(default)]
    pub disk: crate::disk_space::DiskSpaceSummary,
    pub warnings: Vec<String>,
    pub services: Vec<ServiceStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogStream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub service: ServiceId,
    pub ts_ms: u64,
    pub stream: LogStream,
    pub line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePorts {
    #[serde(default = "default_qb_port")]
    pub qbittorrent: u16,
    #[serde(default = "default_prowlarr_port")]
    pub prowlarr: u16,
    #[serde(default = "default_jellyfin_port")]
    pub jellyfin: u16,
    #[serde(default = "default_plex_port")]
    pub plex: u16,
}

impl Default for ServicePorts {
    fn default() -> Self {
        Self {
            qbittorrent: default_qb_port(),
            prowlarr: default_prowlarr_port(),
            jellyfin: default_jellyfin_port(),
            plex: default_plex_port(),
        }
    }
}

fn default_qb_port() -> u16 {
    8088
}
fn default_prowlarr_port() -> u16 {
    9696
}
fn default_jellyfin_port() -> u16 {
    8096
}
fn default_plex_port() -> u16 {
    32400
}
fn default_ui_port() -> u16 {
    7860
}
fn default_idle_sleep_mins() -> u64 {
    15
}
fn default_version() -> String {
    "1.0.0".to_string()
}
fn default_tv_profile() -> String {
    "lg-c5".to_string()
}
fn default_upload_limit() -> u32 {
    2048
}
fn default_dotnet_heap_mb() -> u64 {
    256
}

/// Configuration loaded from `<InstallDir>\lighting-arrs.json` (with fallback to legacy `mediastack.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightingConfig {
    #[serde(default = "default_version")]
    pub version: String,
    pub install_dir: PathBuf,
    #[serde(default)]
    pub movies_dir: PathBuf,
    #[serde(default)]
    pub tv_dir: PathBuf,
    #[serde(default = "default_tv_profile")]
    pub tv_profile: String,
    #[serde(
        rename = "uploadLimitKB",
        alias = "uploadLimitKb",
        default = "default_upload_limit"
    )]
    pub upload_limit_kb: u32,
    #[serde(default = "default_ui_port")]
    pub ui_port: u16,
    #[serde(default = "default_idle_sleep_mins")]
    pub idle_sleep_mins: u64,
    #[serde(default)]
    pub tmdb_api_key: String,
    #[serde(default)]
    pub ports: ServicePorts,
    #[serde(default)]
    pub config_dir: Option<PathBuf>,
    #[serde(default)]
    pub downloads_dir: Option<PathBuf>,
    #[serde(default)]
    pub download_engine: DownloadEngineKind,
    #[serde(default)]
    pub bound_nic: Option<String>,
    #[serde(default)]
    pub jellyfin_api_key: String,
    #[serde(default = "default_dotnet_heap_mb")]
    pub dotnet_heap_hard_limit_mb: u64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl LightingConfig {
    pub fn from_install_dir(dir: &Path) -> Result<Self, ConfigError> {
        if !dir.is_dir() {
            return Err(ConfigError::MissingInstallDir(dir.to_path_buf()));
        }
        let primary = dir.join("lighting-arrs.json");
        let legacy = dir.join("mediastack.json");
        let meta_path = if primary.is_file() {
            Some(primary)
        } else if legacy.is_file() {
            Some(legacy)
        } else {
            None
        };

        if let Some(path) = meta_path {
            let raw = std::fs::read_to_string(&path).map_err(|source| ConfigError::Io {
                path: path.clone(),
                source,
            })?;
            let trimmed = raw.trim_start_matches('\u{feff}');
            let mut cfg: LightingConfig = serde_json::from_str(trimmed)
                .map_err(|source| ConfigError::Json { path, source })?;
            cfg.install_dir = dir.to_path_buf();
            Ok(cfg)
        } else {
            Ok(Self::default_for_dir(dir.to_path_buf()))
        }
    }

    pub fn default_for_dir(install_dir: PathBuf) -> Self {
        Self {
            version: default_version(),
            install_dir,
            movies_dir: PathBuf::new(),
            tv_dir: PathBuf::new(),
            tv_profile: default_tv_profile(),
            upload_limit_kb: default_upload_limit(),
            ui_port: default_ui_port(),
            idle_sleep_mins: default_idle_sleep_mins(),
            tmdb_api_key: String::new(),
            ports: ServicePorts::default(),
            config_dir: None,
            downloads_dir: None,
            download_engine: DownloadEngineKind::default(),
            bound_nic: None,
            jellyfin_api_key: String::new(),
            dotnet_heap_hard_limit_mb: default_dotnet_heap_mb(),
            extra: BTreeMap::new(),
        }
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        let path = self.install_dir.join("lighting-arrs.json");
        let payload = serde_json::to_string_pretty(self).map_err(|source| ConfigError::Json {
            path: path.clone(),
            source,
        })?;
        std::fs::write(&path, payload).map_err(|source| ConfigError::Io { path, source })
    }

    pub fn resolved_tmdb_key(&self) -> Option<String> {
        let local = self.tmdb_api_key.trim();
        if !local.is_empty() {
            return Some(local.to_string());
        }
        std::env::var("TMDB_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn apps_dir(&self) -> PathBuf {
        self.install_dir.join("apps")
    }

    pub fn resolve_config_dir(&self) -> PathBuf {
        self.config_dir
            .clone()
            .unwrap_or_else(|| self.install_dir.join("config"))
    }

    pub fn resolve_downloads_dir(&self) -> PathBuf {
        self.downloads_dir
            .clone()
            .unwrap_or_else(|| self.install_dir.join("downloads"))
    }

    pub fn is_service_enabled(&self, _id: ServiceId) -> bool {
        true
    }

    pub fn port_for(&self, id: ServiceId) -> u16 {
        match id {
            ServiceId::Qbittorrent => self.ports.qbittorrent,
            ServiceId::Prowlarr => self.ports.prowlarr,
        }
    }

    pub fn webui_url(&self, id: ServiceId) -> String {
        format!("http://127.0.0.1:{}", self.port_for(id))
    }

    pub fn jellyfin_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.ports.jellyfin)
    }

    pub fn plex_url(&self) -> String {
        format!("http://127.0.0.1:{}/web", self.ports.plex)
    }

    pub fn is_valid_install_layout(&self) -> bool {
        self.install_dir.is_dir() && self.apps_dir().is_dir()
    }

    pub fn is_prowlarr_installed(&self) -> bool {
        self.apps_dir()
            .join("prowlarr")
            .join("Prowlarr.Console.exe")
            .is_file()
    }

    pub fn is_qb_installed(&self) -> bool {
        self.apps_dir()
            .join("qbittorrent")
            .join("qbittorrent.exe")
            .is_file()
    }

    pub fn is_download_engine_ready(&self) -> bool {
        match self.download_engine {
            DownloadEngineKind::EmbeddedRqbit => true,
            DownloadEngineKind::Qbittorrent => self.is_qb_installed(),
        }
    }

    pub fn resolve_rqbit_config_dir(&self) -> PathBuf {
        self.resolve_config_dir().join("rqbit")
    }

    pub fn resolve_incomplete_dir(&self) -> PathBuf {
        self.resolve_downloads_dir().join("incomplete")
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PointerFile {
    install_dir: PathBuf,
}

fn pointer_file_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("LightingArrs").join("pointer.json"))
}

fn legacy_pointer_file_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("MediaStack").join("pointer.json"))
}

pub fn save_install_dir_pointer(install_dir: &Path) -> Result<(), ConfigError> {
    let Some(path) = pointer_file_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let payload = serde_json::to_string_pretty(&PointerFile {
        install_dir: install_dir.to_path_buf(),
    })
    .map_err(|source| ConfigError::Json {
        path: path.clone(),
        source,
    })?;
    std::fs::write(&path, payload).map_err(|source| ConfigError::Io { path, source })
}

pub fn read_install_dir_pointer() -> Option<PathBuf> {
    for candidate in [pointer_file_path(), legacy_pointer_file_path()]
        .into_iter()
        .flatten()
    {
        if let Ok(raw) = std::fs::read_to_string(&candidate) {
            if let Ok(ptr) = serde_json::from_str::<PointerFile>(raw.trim_start_matches('\u{feff}'))
            {
                if ptr.install_dir.is_dir() {
                    return Some(ptr.install_dir);
                }
            }
        }
    }
    None
}

/// Discovery precedence:
/// 1. CLI `--install-dir <PATH>`
/// 2. Portable sibling `<exe_dir>\lighting-arrs.json` or `mediastack.json`
/// 3. `%LOCALAPPDATA%\LightingArrs\pointer.json` (or legacy `MediaStack`)
/// 4. Well-known Windows portable directories (`D:\LightingArrs`, `D:\MediaStack`)
pub fn discover_install_dir(cli_override: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(dir) = cli_override {
        if dir.is_dir() {
            return Some(dir);
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if exe_dir.join("lighting-arrs.json").is_file()
                || exe_dir.join("mediastack.json").is_file()
                || exe_dir.join("apps").is_dir()
            {
                return Some(exe_dir.to_path_buf());
            }
        }
    }

    if let Some(ptr) = read_install_dir_pointer() {
        return Some(ptr);
    }

    for well_known in [Path::new(r"D:\LightingArrs"), Path::new(r"D:\MediaStack")] {
        if well_known.join("apps").is_dir() {
            return Some(well_known.to_path_buf());
        }
    }

    None
}

pub fn parse_cli_install_dir<I, S>(args: I) -> Option<PathBuf>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        if s == "--install-dir" {
            return iter.next().map(|v| PathBuf::from(v.as_ref()));
        }
        if let Some(rest) = s.strip_prefix("--install-dir=") {
            if !rest.is_empty() {
                return Some(PathBuf::from(rest));
            }
        }
    }
    None
}

pub fn has_minimized_flag<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|a| a.as_ref() == "--minimized")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_config_round_trips_losslessly() {
        let dir = tempfile::tempdir().unwrap();
        let raw_json = r#"{
            "version": "1.0.0",
            "installDir": "D:\\OldLocation",
            "moviesDir": "D:\\电影",
            "tvDir": "D:\\电视剧",
            "tvProfile": "lg-c5",
            "uploadLimitKB": 1200,
            "uiPort": 7860,
            "idleSleepMins": 10,
            "tmdbApiKey": "abc123",
            "customFutureFlag": "keep-me",
            "ports": {
                "qbittorrent": 8090,
                "prowlarr": 9696,
                "plex": 32400
            }
        }"#;
        std::fs::write(dir.path().join("lighting-arrs.json"), raw_json).unwrap();

        let cfg = LightingConfig::from_install_dir(dir.path()).unwrap();
        assert_eq!(cfg.install_dir, dir.path());
        assert_eq!(cfg.ports.qbittorrent, 8090);
        assert_eq!(cfg.upload_limit_kb, 1200);
        assert_eq!(cfg.ui_port, 7860);
        assert_eq!(cfg.idle_sleep_mins, 10);
        assert_eq!(cfg.resolved_tmdb_key().as_deref(), Some("abc123"));
        assert_eq!(
            cfg.extra.get("customFutureFlag").and_then(|v| v.as_str()),
            Some("keep-me")
        );

        cfg.save().unwrap();
        let reloaded = LightingConfig::from_install_dir(dir.path()).unwrap();
        assert_eq!(reloaded.movies_dir, PathBuf::from(r"D:\电影"));
        assert_eq!(reloaded.tv_dir, PathBuf::from(r"D:\电视剧"));
    }

    #[test]
    fn service_state_serializes_matching_frontend_contract() {
        let crashed = ServiceState::Crashed {
            exit_code: Some(42),
            restarts: 2,
            next_retry_ms: Some(5000),
        };
        let val = serde_json::to_value(&crashed).unwrap();
        assert_eq!(val["kind"], "crashed");
        assert_eq!(val["exitCode"], 42);
        assert_eq!(val["restarts"], 2);
        assert_eq!(val["nextRetryMs"], 5000);

        let running = serde_json::to_value(ServiceState::Running).unwrap();
        assert_eq!(running, serde_json::json!({ "kind": "running" }));
    }

    #[test]
    fn cli_flag_parsing_handles_both_forms() {
        assert_eq!(
            parse_cli_install_dir(["exe", "--install-dir", "D:\\MediaStack"]),
            Some(PathBuf::from("D:\\MediaStack"))
        );
        assert_eq!(
            parse_cli_install_dir(["exe", "--install-dir=E:\\Stack"]),
            Some(PathBuf::from("E:\\Stack"))
        );
        assert!(has_minimized_flag(["exe", "--minimized"]));
        assert!(!has_minimized_flag(["exe"]));
    }
}
