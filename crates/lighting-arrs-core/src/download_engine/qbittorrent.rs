use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;

use crate::download_engine::{DownloadEngine, DownloadEngineKind, ServiceLaunchSpec};
use crate::state::LightingConfig;

/// Returns the portable `qBittorrent.ini` path inside `<InstallDir>\apps\qbittorrent\profile`.
pub fn qbittorrent_ini_path(cfg: &LightingConfig) -> PathBuf {
    cfg.apps_dir()
        .join("qbittorrent")
        .join("profile")
        .join("qBittorrent")
        .join("config")
        .join("qBittorrent.ini")
}

/// Returns the portable `categories.json` path for qBittorrent.
pub fn qbittorrent_categories_path(cfg: &LightingConfig) -> PathBuf {
    cfg.apps_dir()
        .join("qbittorrent")
        .join("profile")
        .join("qBittorrent")
        .join("config")
        .join("categories.json")
}

/// Updates portable `categories.json` so `movies` and `tv` save directly to the configured media folders.
pub fn sync_qb_categories(cfg: &LightingConfig) -> Result<(), String> {
    if cfg.movies_dir.as_os_str().is_empty() && cfg.tv_dir.as_os_str().is_empty() {
        return Ok(());
    }
    let path = qbittorrent_categories_path(cfg);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建 qBittorrent 配置目录: {e}"))?;
    }
    let mut map: serde_json::Map<String, serde_json::Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    if !cfg.movies_dir.as_os_str().is_empty() {
        map.insert(
            "movies".to_string(),
            serde_json::json!({ "save_path": cfg.movies_dir.display().to_string() }),
        );
    }
    if !cfg.tv_dir.as_os_str().is_empty() {
        map.insert(
            "tv".to_string(),
            serde_json::json!({ "save_path": cfg.tv_dir.display().to_string() }),
        );
    }

    let payload = serde_json::to_string_pretty(&serde_json::Value::Object(map))
        .map_err(|e| format!("序列化 categories.json 失败: {e}"))?;
    std::fs::write(&path, payload).map_err(|e| format!("写入 categories.json 失败: {e}"))
}

/// Reads a key under a given `[Section]` in portable `qBittorrent.ini`.
pub fn read_ini_key(cfg: &LightingConfig, section: &str, key: &str) -> Option<String> {
    let ini_path = qbittorrent_ini_path(cfg);
    let content = std::fs::read_to_string(&ini_path).ok()?;
    let target_section = format!("[{section}]");
    let mut in_section = false;

    for line in content.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed.eq_ignore_ascii_case(&target_section);
            continue;
        }
        if in_section {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    let val = v.trim();
                    if !val.is_empty() {
                        return Some(val.to_string());
                    }
                    return None;
                }
            }
        }
    }
    None
}

/// Safely inserts or updates key/value pairs under `[section]` in `qBittorrent.ini`
/// without clobbering unrelated settings. Returns `Ok(true)` if any value changed.
pub fn upsert_ini_keys(
    cfg: &LightingConfig,
    section: &str,
    entries: &[(&str, String)],
) -> Result<bool, String> {
    let ini_path = qbittorrent_ini_path(cfg);
    if let Some(parent) = ini_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建 qBittorrent 配置目录: {e}"))?;
    }

    let existing = if ini_path.is_file() {
        std::fs::read_to_string(&ini_path)
            .map_err(|e| format!("读取 qBittorrent.ini 失败: {e}"))?
    } else {
        String::new()
    };

    let line_ending = if existing.contains("\r\n") || existing.is_empty() {
        "\r\n"
    } else {
        "\n"
    };

    let mut lines: Vec<String> = existing
        .trim_start_matches('\u{feff}')
        .lines()
        .map(String::from)
        .collect();

    let target_section = format!("[{section}]");
    let mut changed = false;

    for (key, value) in entries {
        let mut in_section = false;
        let mut section_header_idx: Option<usize> = None;
        let mut key_idx: Option<usize> = None;
        let mut already_same = false;

        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_section = trimmed.eq_ignore_ascii_case(&target_section);
                if in_section {
                    section_header_idx = Some(idx);
                }
                continue;
            }
            if in_section {
                if let Some((k, v)) = trimmed.split_once('=') {
                    if k.trim().eq_ignore_ascii_case(key) {
                        if v.trim() == value.as_str() {
                            already_same = true;
                        } else {
                            key_idx = Some(idx);
                        }
                        break;
                    }
                }
            }
        }

        if already_same {
            continue;
        }

        let formatted = format!("{key}={value}");
        if let Some(idx) = key_idx {
            lines[idx] = formatted;
        } else if let Some(header_idx) = section_header_idx {
            lines.insert(header_idx + 1, formatted);
        } else {
            if !lines.is_empty() && !lines.last().map(|l| l.trim().is_empty()).unwrap_or(true) {
                lines.push(String::new());
            }
            lines.push(target_section.clone());
            lines.push(formatted);
        }
        changed = true;
    }

    if !changed {
        return Ok(false);
    }

    let mut out = lines.join(line_ending);
    out.push_str(line_ending);
    std::fs::write(&ini_path, out).map_err(|e| format!("写入 qBittorrent.ini 失败: {e}"))?;
    Ok(true)
}

/// Safely inserts or updates `Session\DiskIOType=Posix` under `[BitTorrent]` in `qBittorrent.ini`
/// without clobbering any existing settings. Returns `Ok(true)` if modified, `Ok(false)` if already set.
pub fn apply_posix_disk_io_fix(cfg: &LightingConfig) -> Result<bool, String> {
    upsert_ini_keys(
        cfg,
        "BitTorrent",
        &[("Session\\DiskIOType", "Posix".to_string())],
    )
}

/// Persists `Session\GlobalMaxUploadRate` (bytes/sec) into portable `qBittorrent.ini`.
pub fn sync_qb_upload_limit(cfg: &LightingConfig) -> Result<bool, String> {
    let bytes_per_sec = u64::from(cfg.upload_limit_kb).saturating_mul(1024);
    upsert_ini_keys(
        cfg,
        "BitTorrent",
        &[("Session\\GlobalMaxUploadRate", bytes_per_sec.to_string())],
    )
}

/// Persists network interface binding into portable `qBittorrent.ini`.
pub fn sync_qb_interface(
    cfg: &LightingConfig,
    interface_id: &str,
    interface_name: &str,
) -> Result<bool, String> {
    upsert_ini_keys(
        cfg,
        "BitTorrent",
        &[
            ("Session\\Interface", interface_id.trim().to_string()),
            ("Session\\InterfaceName", interface_name.trim().to_string()),
        ],
    )
}

/// Returns the currently bound qBittorrent network interface name (or ID) from `qBittorrent.ini`.
pub fn read_qb_bound_interface(cfg: &LightingConfig) -> Option<String> {
    read_ini_key(cfg, "BitTorrent", "Session\\InterfaceName")
        .or_else(|| read_ini_key(cfg, "BitTorrent", "Session\\Interface"))
}

/// Hidden portable qBittorrent sidecar managed under a Win32 Job Object.
pub struct QbittorrentSidecar;

#[async_trait]
impl DownloadEngine for QbittorrentSidecar {
    fn kind(&self) -> DownloadEngineKind {
        DownloadEngineKind::Qbittorrent
    }

    fn launch_spec(&self, cfg: &LightingConfig) -> ServiceLaunchSpec {
        let qb_dir = cfg.apps_dir().join("qbittorrent");
        ServiceLaunchSpec {
            exe: qb_dir.join("qbittorrent.exe"),
            args: vec!["--no-splash".to_string()],
            work_dir: qb_dir,
            env_overrides: Vec::new(),
        }
    }

    fn preflight_warnings(&self, cfg: &LightingConfig) -> Vec<String> {
        let mut warnings = Vec::new();
        let ini_path = qbittorrent_ini_path(cfg);

        if let Ok(content) = std::fs::read_to_string(&ini_path) {
            let has_safe_disk_io = content.lines().any(|line| {
                let l = line.trim();
                l.eq_ignore_ascii_case("Session\\DiskIOType=Posix")
                    || l.eq_ignore_ascii_case("Session\\DiskIOType=SimplePreadPwrite")
            });
            if !has_safe_disk_io {
                warnings.push(
                    "qBittorrent.ini 未设置 Session\\DiskIOType=Posix，libtorrent 2.x 在 Windows 下可能触发 mmap 内存膨胀。"
                        .to_string(),
                );
            }
        }

        warnings
    }

    async fn graceful_shutdown(
        &self,
        http: &reqwest::Client,
        cfg: &LightingConfig,
    ) -> Result<(), String> {
        let url = format!(
            "http://127.0.0.1:{}/api/v2/app/shutdown",
            cfg.ports.qbittorrent
        );
        let _ = http.post(&url).timeout(Duration::from_secs(2)).send().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_posix_disk_io_fix_inserts_updates_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = LightingConfig::default_for_dir(dir.path().to_path_buf());
        let ini_path = qbittorrent_ini_path(&cfg);
        std::fs::create_dir_all(ini_path.parent().unwrap()).unwrap();

        std::fs::write(
            &ini_path,
            "[LegalNotice]\r\nAccepted=true\r\n\r\n[BitTorrent]\r\nSession\\BTProtocol=TCP\r\n\r\n[Preferences]\r\nWebUI\\Port=8088\r\n",
        )
        .unwrap();
        assert!(apply_posix_disk_io_fix(&cfg).unwrap());
        let content = std::fs::read_to_string(&ini_path).unwrap();
        assert!(content.contains("Session\\DiskIOType=Posix"));
        assert!(!apply_posix_disk_io_fix(&cfg).unwrap());

        assert!(sync_qb_upload_limit(&cfg).unwrap());
        assert_eq!(
            read_ini_key(&cfg, "BitTorrent", "Session\\GlobalMaxUploadRate").as_deref(),
            Some("512000")
        );
        assert!(!sync_qb_upload_limit(&cfg).unwrap());

        assert!(sync_qb_interface(&cfg, "{GUID-123}", "Ethernet").unwrap());
        assert_eq!(read_qb_bound_interface(&cfg).as_deref(), Some("Ethernet"));
    }
}
