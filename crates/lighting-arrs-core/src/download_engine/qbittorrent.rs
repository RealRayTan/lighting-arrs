use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;

use crate::arr_bridge::{
    DownloadDeckSnapshot, DownloadTask, EngineHealthSummary, HealthCheckItem, PeerBreakdown,
    TorrentDetailSnapshot, TorrentFileItem, TorrentPeerItem,
};
use crate::disk_space::{probe_media_disk_space, DiskSpaceSummary};
use crate::download_engine::{
    AddSource, DownloadBackend, DownloadEngine, DownloadEngineKind, ServiceLaunchSpec,
};
use crate::net_tuner::NetworkAdapterInfo;
use crate::state::{LightingConfig, ServiceState};
use crate::tracker_probe::{
    enrich_magnet_with_doh_trackers, resolve_doh_dht_bootstrap_nodes,
    resolve_doh_direct_ip_trackers,
};

const QB_API_TIMEOUT: Duration = Duration::from_secs(4);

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
        std::fs::read_to_string(&ini_path).map_err(|e| format!("读取 qBittorrent.ini 失败: {e}"))?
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

#[derive(Debug, Deserialize)]
struct QbTransferInfo {
    #[serde(default)]
    dl_info_speed: i64,
    #[serde(default)]
    up_info_speed: i64,
    #[serde(default)]
    dht_nodes: i64,
    #[serde(default)]
    connection_status: String,
}

#[derive(Debug, Deserialize)]
struct QbTorrentInfo {
    #[serde(default)]
    hash: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    total_size: i64,
    #[serde(default)]
    progress: f32,
    #[serde(default)]
    dlspeed: i64,
    #[serde(default)]
    upspeed: i64,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    state: String,
    #[serde(default)]
    num_seeds: i64,
    #[serde(default)]
    num_complete: i64,
    #[serde(default)]
    num_leechs: i64,
    #[serde(default)]
    num_incomplete: i64,
    #[serde(default)]
    seeding_time: i64,
}

#[derive(Debug, Deserialize)]
struct QbTorrentPeersResponse {
    #[serde(default)]
    peers: HashMap<String, QbPeerEntry>,
}

#[derive(Debug, Deserialize)]
struct QbPeerEntry {
    #[serde(default)]
    ip: String,
    #[serde(default)]
    port: i64,
    #[serde(default)]
    client: String,
    #[serde(default)]
    connection: String,
    #[serde(default)]
    flags: String,
    #[serde(default)]
    downloaded: i64,
    #[serde(default)]
    uploaded: i64,
}

#[derive(Debug, Deserialize)]
struct QbTrackerEntry {
    #[serde(default)]
    url: String,
    #[serde(default)]
    status: i32,
    #[serde(default)]
    num_peers: i32,
    #[serde(default)]
    num_seeds: i32,
}

#[derive(Debug, Deserialize)]
struct QbFileEntry {
    #[serde(default)]
    index: Option<i64>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    priority: i32,
}

fn clamp_u64(v: i64) -> u64 {
    v.max(0) as u64
}

fn clamp_u32(v: i64) -> u32 {
    v.clamp(0, i64::from(u32::MAX)) as u32
}

fn clamp_usize(v: i64) -> usize {
    usize::try_from(v.max(0)).unwrap_or(usize::MAX)
}

#[derive(Debug, Deserialize)]
struct QbNetInterface {
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: String,
}

fn is_qb_paused_state(state: &str) -> bool {
    matches!(state, "pausedDL" | "pausedUP" | "stoppedDL" | "stoppedUP")
}

pub(crate) fn build_torrent_multipart_body(
    boundary: &str,
    torrent_bytes: &[u8],
    category: &str,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(torrent_bytes.len() + 256);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"torrents\"; filename=\"release.torrent\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: application/x-bittorrent\r\n\r\n");
    body.extend_from_slice(torrent_bytes);
    body.extend_from_slice(b"\r\n");
    if !category.is_empty() {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Disposition: form-data; name=\"category\"\r\n\r\n");
        body.extend_from_slice(category.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

fn format_gib(bytes: u64) -> String {
    let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gib >= 1024.0 {
        format!("{:.2} TB", gib / 1024.0)
    } else {
        format!("{gib:.1} GB")
    }
}

fn build_qb_health_summary(
    online: bool,
    active_nic: Option<&str>,
    dht_nodes: usize,
    conn_status: &str,
    peers: &PeerBreakdown,
    disk: &DiskSpaceSummary,
    upload_limit_kb: u32,
) -> EngineHealthSummary {
    let mut checks = Vec::new();
    let mut worst_level = if online { "ok" } else { "idle" };
    let mut elevate = |lvl: &'static str| {
        worst_level = match (worst_level, lvl) {
            ("error", _) | (_, "error") => "error",
            ("warn", _) | (_, "warn") => "warn",
            ("ok", _) | (_, "ok") => "ok",
            _ => "idle",
        };
    };

    if let Some(nic) = active_nic.filter(|s| !s.trim().is_empty()) {
        checks.push(HealthCheckItem {
            id: "nic".to_string(),
            level: "ok".to_string(),
            title: format!("物理网卡「{nic}」已绑定"),
            detail: "qBittorrent (libtorrent 2.0) 已锁定物理网卡直连，防 TUN 代理回环。"
                .to_string(),
            action_label: None,
            action_kind: None,
        });
    } else {
        elevate("warn");
        checks.push(HealthCheckItem {
            id: "nic".to_string(),
            level: "warn".to_string(),
            title: "未绑定物理网卡".to_string(),
            detail: "建议绑定物理宽带网卡以防 BT 流量绕行 TUN 代理。".to_string(),
            action_label: Some("去绑定物理网卡".to_string()),
            action_kind: Some("engines".to_string()),
        });
    }

    let up_text = if upload_limit_kb > 0 {
        format!("上行限速 {upload_limit_kb} KB/s，分享率 0.05 / 1 分钟自动停种")
    } else {
        "当前未限速上行（建议设 200–500 KB/s 防 PCDN）".to_string()
    };
    checks.push(HealthCheckItem {
        id: "engine".to_string(),
        level: "ok".to_string(),
        title: "libtorrent 2.0 满血引擎（纯 TCP + 加密 + DoH 直连 Tracker）".to_string(),
        detail: format!("静默托管无弹窗，闲置自动退出归零内存；{up_text}。"),
        action_label: None,
        action_kind: None,
    });

    if let Some(worst_vol) = disk.volumes.iter().min_by_key(|v| v.free_bytes) {
        if worst_vol.critical_space {
            elevate("error");
            checks.push(HealthCheckItem {
                id: "disk".to_string(),
                level: "error".to_string(),
                title: format!(
                    "{} ({}) 剩余 {}，空间严重不足",
                    worst_vol.label,
                    worst_vol.root,
                    format_gib(worst_vol.free_bytes)
                ),
                detail: "4K 蓝光原盘通常需 40–90 GB，请清理磁盘或更改目录。".to_string(),
                action_label: Some("修改入库目录".to_string()),
                action_kind: Some("settings".to_string()),
            });
        } else if worst_vol.low_space {
            elevate("warn");
            checks.push(HealthCheckItem {
                id: "disk".to_string(),
                level: "warn".to_string(),
                title: format!(
                    "{} ({}) 剩余 {}，余量偏紧",
                    worst_vol.label,
                    worst_vol.root,
                    format_gib(worst_vol.free_bytes)
                ),
                detail: "剩余不足 100 GB，下载 4K 整季或大体积原盘前请注意余量。".to_string(),
                action_label: Some("检查目录".to_string()),
                action_kind: Some("settings".to_string()),
            });
        } else {
            checks.push(HealthCheckItem {
                id: "disk".to_string(),
                level: "ok".to_string(),
                title: format!(
                    "{} ({}) 剩余 {}",
                    worst_vol.label,
                    worst_vol.root,
                    format_gib(worst_vol.free_bytes)
                ),
                detail: format!(
                    "总容量 {}（已用 {:.0}%），可放心直落 4K 原盘。",
                    format_gib(worst_vol.total_bytes),
                    worst_vol.used_percent
                ),
                action_label: None,
                action_kind: None,
            });
        }
    }

    if online {
        let conn_desc = match conn_status {
            "connected" => "外网直连正常 (Connected)",
            "firewalled" => "防火墙/NAT 中 (Firewalled)",
            other if !other.is_empty() => other,
            _ => "在线",
        };
        checks.push(HealthCheckItem {
            id: "dht".to_string(),
            level: "ok".to_string(),
            title: format!("DHT {dht_nodes} 节点 · {conn_desc}"),
            detail: format!(
                "当前活跃 {} 节点（做种 {}），发现候选 {} 节点。",
                peers.live, peers.live_seeders, peers.seen
            ),
            action_label: None,
            action_kind: None,
        });
    } else {
        checks.push(HealthCheckItem {
            id: "sleep".to_string(),
            level: "ok".to_string(),
            title: "qBittorrent 深度休眠中（0 MB 内存）".to_string(),
            detail: "点片下载时将静默无窗冷启，闲置达到阈值后自动退出释放内存。".to_string(),
            action_label: Some("手动唤醒".to_string()),
            action_kind: Some("wake".to_string()),
        });
    }

    let nic_short = active_nic.unwrap_or("默认路由");
    let headline = match worst_level {
        "error" => "磁盘空间严重不足 · 请先清理或调整目录".to_string(),
        "warn" => checks
            .iter()
            .find(|c| c.level == "warn")
            .map(|c| c.title.clone())
            .unwrap_or_else(|| format!("{nic_short} · 存在提醒项")),
        "idle" => format!("深度休眠 (0 MB) · qBittorrent ({nic_short}) 就绪"),
        _ => format!("{nic_short} · libtorrent 2.0 满血运行中"),
    };

    EngineHealthSummary {
        level: worst_level.to_string(),
        headline,
        checks,
    }
}

/// Fetches live qBittorrent transfer speeds and torrent list via WebAPI v2.
pub async fn fetch_qb_snapshot(
    http: &reqwest::Client,
    cfg: &LightingConfig,
) -> DownloadDeckSnapshot {
    let disk = probe_media_disk_space(&cfg.movies_dir, &cfg.tv_dir);
    let active_nic = read_qb_bound_interface(cfg);
    let offline_snap = || {
        let health = build_qb_health_summary(
            false,
            active_nic.as_deref(),
            0,
            "",
            &PeerBreakdown::default(),
            &disk,
            cfg.upload_limit_kb,
        );
        DownloadDeckSnapshot {
            online: false,
            active_nic: active_nic.clone(),
            encryption_mode: "libtorrent 2.0".to_string(),
            upload_limit_kb: cfg.upload_limit_kb,
            disk: disk.clone(),
            health,
            ..Default::default()
        }
    };

    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let transfer_fut = http
        .get(format!("{base}/api/v2/transfer/info"))
        .timeout(QB_API_TIMEOUT)
        .send();
    let torrents_fut = http
        .get(format!("{base}/api/v2/torrents/info"))
        .timeout(QB_API_TIMEOUT)
        .send();

    let (transfer_res, torrents_res) = tokio::join!(transfer_fut, torrents_fut);

    let Ok(transfer_resp) = transfer_res else {
        return offline_snap();
    };
    let Ok(torrents_resp) = torrents_res else {
        return offline_snap();
    };
    if !transfer_resp.status().is_success() || !torrents_resp.status().is_success() {
        return offline_snap();
    }

    let transfer = match transfer_resp.json::<QbTransferInfo>().await {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!(error = %err, "Failed to parse qBittorrent /api/v2/transfer/info");
            return offline_snap();
        }
    };
    let raw_torrents = match torrents_resp.json::<Vec<QbTorrentInfo>>().await {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!(error = %err, "Failed to parse qBittorrent /api/v2/torrents/info");
            return offline_snap();
        }
    };

    let mut pb = PeerBreakdown::default();
    let mut tasks: Vec<DownloadTask> = raw_torrents
        .into_iter()
        .map(|t| {
            let paused = is_qb_paused_state(&t.state);
            let size_bytes = if t.size > 0 {
                clamp_u64(t.size)
            } else {
                clamp_u64(t.total_size)
            };
            let num_seeds = clamp_u32(t.num_seeds);
            let num_leechs = clamp_u32(t.num_leechs);
            let num_complete = clamp_u32(t.num_complete);
            let num_incomplete = clamp_u32(t.num_incomplete);
            let active_peers = num_seeds.saturating_add(num_leechs);
            pb.live = pb.live.saturating_add(active_peers);
            pb.live_seeders = pb.live_seeders.saturating_add(num_seeds);
            pb.seen = pb
                .seen
                .saturating_add(num_complete.saturating_add(num_incomplete));
            let seeds = if active_peers > 0 {
                active_peers
            } else {
                num_complete
            };
            DownloadTask {
                hash: t.hash,
                name: t.name,
                category: t.category,
                size_bytes,
                progress: t.progress.clamp(0.0, 1.0),
                dlspeed_bps: clamp_u64(t.dlspeed),
                upspeed_bps: clamp_u64(t.upspeed),
                eta_secs: t.eta,
                state: t.state,
                paused,
                seeds,
                seeding_time_secs: clamp_u64(t.seeding_time),
            }
        })
        .collect();

    tasks.sort_by(|a, b| {
        let a_incomplete = a.progress < 0.9999;
        let b_incomplete = b.progress < 0.9999;
        b_incomplete
            .cmp(&a_incomplete)
            .then_with(|| a.paused.cmp(&b.paused))
            .then_with(|| b.dlspeed_bps.cmp(&a.dlspeed_bps))
            .then_with(|| a.name.cmp(&b.name))
    });

    let dht_nodes = clamp_usize(transfer.dht_nodes);
    let health = build_qb_health_summary(
        true,
        active_nic.as_deref(),
        dht_nodes,
        &transfer.connection_status,
        &pb,
        &disk,
        cfg.upload_limit_kb,
    );

    DownloadDeckSnapshot {
        online: true,
        down_bps: clamp_u64(transfer.dl_info_speed),
        up_bps: clamp_u64(transfer.up_info_speed),
        tasks,
        peer_breakdown: pb,
        dht_nodes,
        tracker_count: 0,
        active_nic,
        encryption_mode: "libtorrent 2.0".to_string(),
        upload_limit_kb: cfg.upload_limit_kb,
        disk,
        health,
    }
}

fn bucket_qb_piece_states(states: &[i32], max_buckets: usize) -> (u32, u32, Vec<u8>) {
    let total = states.len();
    if total == 0 {
        return (0, 0, Vec::new());
    }
    let have_total = states.iter().filter(|&&s| s == 2).count() as u32;
    let bucket_count = max_buckets.clamp(1, 240).min(total);
    let mut buckets = Vec::with_capacity(bucket_count);
    for b in 0..bucket_count {
        let start = (b * total) / bucket_count;
        let end = (((b + 1) * total) / bucket_count).max(start + 1).min(total);
        let slice = &states[start..end];
        let all_have = slice.iter().all(|&s| s == 2);
        let any_progress = slice.iter().any(|&s| s == 1 || s == 2);
        buckets.push(if all_have {
            2
        } else if any_progress {
            1
        } else {
            0
        });
    }
    (total as u32, have_total, buckets)
}

pub async fn qb_set_paused(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    hashes: &str,
    paused: bool,
) -> Result<(), String> {
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let v5_ep = if paused { "stop" } else { "start" };
    let v4_ep = if paused { "pause" } else { "resume" };

    let resp = http
        .post(format!("{base}/api/v2/torrents/{v5_ep}"))
        .form(&[("hashes", hashes)])
        .timeout(QB_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("无法连接 qBittorrent: {e}"))?;

    if resp.status().is_success() {
        return Ok(());
    }

    let status = resp.status();
    if status.as_u16() == 404 || status.as_u16() == 405 {
        let fallback = http
            .post(format!("{base}/api/v2/torrents/{v4_ep}"))
            .form(&[("hashes", hashes)])
            .timeout(QB_API_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("qBittorrent v4 兼容调用失败: {e}"))?;

        if fallback.status().is_success() {
            return Ok(());
        }
        return Err(format!(
            "qBittorrent {v4_ep} 返回 HTTP {}",
            fallback.status()
        ));
    }

    Err(format!("qBittorrent {v5_ep} 返回 HTTP {status}"))
}

pub async fn qb_delete(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    hash: &str,
    delete_files: bool,
) -> Result<(), String> {
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let resp = http
        .post(format!("{base}/api/v2/torrents/delete"))
        .form(&[
            ("hashes", hash),
            ("deleteFiles", if delete_files { "true" } else { "false" }),
        ])
        .timeout(QB_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("删除任务失败: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("qBittorrent delete 返回 HTTP {}", resp.status()))
    }
}

pub async fn qb_add_url(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    url: &str,
    category: &str,
) -> Result<(), String> {
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let boundary = "----LightingArrsBoundary9f4e2a7c";
    let mut body = String::new();
    body.push_str(&format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"urls\"\r\n\r\n{url}\r\n"
    ));
    if !category.is_empty() {
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"category\"\r\n\r\n{category}\r\n"
        ));
    }
    body.push_str(&format!("--{boundary}--\r\n"));

    let resp = http
        .post(format!("{base}/api/v2/torrents/add"))
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .timeout(QB_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("推送任务到 qBittorrent 失败: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("qBittorrent add 返回 HTTP {}", resp.status()))
    }
}

pub async fn qb_add_torrent_bytes(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    torrent_bytes: &[u8],
    category: &str,
) -> Result<(), String> {
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let boundary = "----LightingArrsBoundary9f4e2a7c";
    let body = build_torrent_multipart_body(boundary, torrent_bytes, category);

    let resp = http
        .post(format!("{base}/api/v2/torrents/add"))
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .timeout(QB_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("上传种子文件到 qBittorrent 失败: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("qBittorrent add 返回 HTTP {}", resp.status()))
    }
}

pub async fn qb_apply_upload_limit(
    http: &reqwest::Client,
    cfg: &LightingConfig,
) -> Result<(), String> {
    let _ = sync_qb_upload_limit(cfg);
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let bytes = u64::from(cfg.upload_limit_kb).saturating_mul(1024);
    let payload = serde_json::json!({ "up_limit": bytes }).to_string();

    let resp = http
        .post(format!("{base}/api/v2/app/setPreferences"))
        .form(&[("json", payload)])
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map_err(|e| format!("qBittorrent 在线更新限速跳过: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!(
            "qBittorrent setPreferences 返回 HTTP {}",
            resp.status()
        ))
    }
}

/// Resolves 20+ global/Asian/IPv6 public UDP trackers and DHT bootstrap nodes via DoH (`223.5.5.5` / `1.12.12.12`)
/// into direct IPs and applies them to portable qBittorrent alongside `BTProtocol=TCP` and `DiskIOType=Posix`.
/// This ensures physical-NIC binding never loses trackers/DHT to Clash/Mihomo TUN Fake-IP (`198.18.x.x`)
/// and avoids China Mobile UDP/uTP LEDBAT congestion throttling.
pub async fn sync_qb_doh_network_profile(
    http: &reqwest::Client,
    cfg: &LightingConfig,
) -> Result<usize, String> {
    let (trackers, dht_nodes) = tokio::join!(
        resolve_doh_direct_ip_trackers(),
        resolve_doh_dht_bootstrap_nodes()
    );
    let tracker_count = trackers.len();
    let add_trackers = trackers.join("\n");
    let dht_bootstrap_nodes = dht_nodes.join(", ");

    let _ = upsert_ini_keys(
        cfg,
        "BitTorrent",
        &[
            ("Session\\BTProtocol", "TCP".to_string()),
            ("Session\\DiskIOType", "Posix".to_string()),
            ("Session\\AddTrackersEnabled", "true".to_string()),
        ],
    );

    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let payload = serde_json::json!({
        "bittorrent_protocol": 1,
        "disk_io_type": 2,
        "add_trackers_enabled": true,
        "add_trackers": add_trackers,
        "dht_bootstrap_nodes": dht_bootstrap_nodes,
        "connection_speed": 60,
        "max_uploads": 40,
        "max_uploads_per_torrent": 10,
        "send_buffer_watermark": 2048,
        "send_buffer_low_watermark": 256,
        "send_buffer_watermark_factor": 150,
        "file_pool_size": 200,
    })
    .to_string();

    let resp = http
        .post(format!("{base}/api/v2/app/setPreferences"))
        .form(&[("json", payload)])
        .timeout(QB_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("qBittorrent 写入 DoH 直连 Tracker 失败: {e}"))?;

    if resp.status().is_success() {
        Ok(tracker_count)
    } else {
        Err(format!(
            "qBittorrent setPreferences (DoH Trackers) 返回 HTTP {}",
            resp.status()
        ))
    }
}

pub async fn qb_bind_interface_adapter(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    target: &NetworkAdapterInfo,
) -> Result<String, String> {
    sync_qb_interface(cfg, &target.id, &target.friendly_name)?;

    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let mut applied_live = false;
    if let Ok(resp) = http
        .get(format!("{base}/api/v2/app/networkInterfaceList"))
        .timeout(Duration::from_secs(2))
        .send()
        .await
    {
        if let Ok(ifaces) = resp.json::<Vec<QbNetInterface>>().await {
            if let Some(matched) = ifaces.iter().find(|i| {
                i.name.eq_ignore_ascii_case(&target.friendly_name)
                    || i.value.eq_ignore_ascii_case(&target.id)
            }) {
                let prefs = serde_json::json!({
                    "current_network_interface": matched.value,
                    "current_network_interface_name": matched.name,
                })
                .to_string();
                if let Ok(set_resp) = http
                    .post(format!("{base}/api/v2/app/setPreferences"))
                    .form(&[("json", prefs)])
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await
                {
                    applied_live = set_resp.status().is_success();
                }
            }
        }
    }

    if applied_live {
        Ok(format!(
            "已将 qBittorrent 绑定至物理网卡「{}」并热生效。",
            target.friendly_name
        ))
    } else {
        Ok(format!(
            "已将物理网卡「{}」写入 qBittorrent.ini，下次唤醒 qBittorrent 自动生效。",
            target.friendly_name
        ))
    }
}

/// External qBittorrent WebAPI v2 implementation of `DownloadBackend`.
pub struct QbittorrentBackend {
    http: reqwest::Client,
}

impl QbittorrentBackend {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
}

#[async_trait]
impl DownloadBackend for QbittorrentBackend {
    fn kind(&self) -> DownloadEngineKind {
        DownloadEngineKind::Qbittorrent
    }

    async fn snapshot(&self, cfg: &LightingConfig) -> DownloadDeckSnapshot {
        fetch_qb_snapshot(&self.http, cfg).await
    }

    async fn add_task(
        &self,
        cfg: &LightingConfig,
        source: AddSource,
        title: &str,
        category: &str,
    ) -> Result<String, String> {
        let cat = if category.eq_ignore_ascii_case("tv") {
            "tv"
        } else {
            "movies"
        };
        match source {
            AddSource::Magnet(uri) => {
                let enriched = enrich_magnet_with_doh_trackers(&uri).await;
                qb_add_url(&self.http, cfg, &enriched, cat).await?;
                Ok(format!("已推送磁力至 qBittorrent ({cat}): {title}"))
            }
            AddSource::TorrentBytes(bytes) => {
                qb_add_torrent_bytes(&self.http, cfg, &bytes, cat).await?;
                Ok(format!(
                    "已通过代理抓取种子并推送至 qBittorrent ({cat}): {title}"
                ))
            }
            AddSource::HttpUrl(url) => {
                qb_add_url(&self.http, cfg, &url, cat).await?;
                Ok(format!("已推送至 qBittorrent ({cat}): {title}"))
            }
        }
    }

    async fn set_paused(
        &self,
        cfg: &LightingConfig,
        hashes: &str,
        paused: bool,
    ) -> Result<(), String> {
        qb_set_paused(&self.http, cfg, hashes, paused).await
    }

    async fn delete_task(
        &self,
        cfg: &LightingConfig,
        hash: &str,
        delete_files: bool,
    ) -> Result<(), String> {
        qb_delete(&self.http, cfg, hash, delete_files).await
    }

    async fn apply_upload_limit(&self, cfg: &LightingConfig) -> Result<(), String> {
        qb_apply_upload_limit(&self.http, cfg).await
    }

    async fn bind_interface(
        &self,
        cfg: &LightingConfig,
        adapter: &NetworkAdapterInfo,
    ) -> Result<String, String> {
        qb_bind_interface_adapter(&self.http, cfg, adapter).await
    }

    async fn wake(&self, _cfg: &LightingConfig) -> Result<(), String> {
        // Process lifecycle for external qBittorrent is managed by Supervisor.
        Ok(())
    }

    async fn sleep(&self, cfg: &LightingConfig) -> Result<(), String> {
        QbittorrentSidecar.graceful_shutdown(&self.http, cfg).await
    }

    async fn runtime_state(&self) -> ServiceState {
        ServiceState::Stopped
    }

    async fn torrent_detail(
        &self,
        cfg: &LightingConfig,
        hash: &str,
    ) -> Result<TorrentDetailSnapshot, String> {
        let target = hash.trim();
        let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);

        let info_fut = self
            .http
            .get(format!("{base}/api/v2/torrents/info"))
            .query(&[("hashes", target)])
            .timeout(QB_API_TIMEOUT)
            .send();
        let peers_fut = self
            .http
            .get(format!("{base}/api/v2/sync/torrentPeers"))
            .query(&[("hash", target)])
            .timeout(QB_API_TIMEOUT)
            .send();
        let trackers_fut = self
            .http
            .get(format!("{base}/api/v2/torrents/trackers"))
            .query(&[("hash", target)])
            .timeout(QB_API_TIMEOUT)
            .send();
        let files_fut = self
            .http
            .get(format!("{base}/api/v2/torrents/files"))
            .query(&[("hash", target)])
            .timeout(QB_API_TIMEOUT)
            .send();
        let pieces_fut = self
            .http
            .get(format!("{base}/api/v2/torrents/pieceStates"))
            .query(&[("hash", target)])
            .timeout(QB_API_TIMEOUT)
            .send();

        let (info_res, peers_res, trackers_res, files_res, pieces_res) =
            tokio::join!(info_fut, peers_fut, trackers_fut, files_fut, pieces_fut);

        let info_list: Vec<QbTorrentInfo> = match info_res {
            Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
            _ => return Err("无法连接 qBittorrent 获取任务详情".to_string()),
        };
        let Some(info) = info_list.into_iter().next() else {
            return Err(format!("未在 qBittorrent 中找到任务: {target}"));
        };

        let mut live_tcp = 0u32;
        let mut live_utp = 0u32;
        let mut peers = Vec::new();
        if let Ok(resp) = peers_res {
            if resp.status().is_success() {
                if let Ok(parsed) = resp.json::<QbTorrentPeersResponse>().await {
                    for (key, p) in parsed.peers {
                        let conn_lower = p.connection.to_ascii_lowercase();
                        let conn_kind = if conn_lower.contains("utp") || conn_lower.contains("μtp")
                        {
                            live_utp += 1;
                            "uTP".to_string()
                        } else {
                            live_tcp += 1;
                            "tcp".to_string()
                        };
                        let port = p.port.clamp(0, i64::from(u16::MAX)) as u16;
                        let addr = if !p.ip.is_empty() && port > 0 {
                            if p.ip.contains(':') {
                                format!("[{}]:{}", p.ip, port)
                            } else {
                                format!("{}:{}", p.ip, port)
                            }
                        } else {
                            key
                        };
                        peers.push(TorrentPeerItem {
                            addr,
                            client: if p.client.trim().is_empty() {
                                "未知客户端".to_string()
                            } else {
                                p.client
                            },
                            conn_kind,
                            state: "live".to_string(),
                            downloaded_bytes: clamp_u64(p.downloaded),
                            uploaded_bytes: clamp_u64(p.uploaded),
                            errors: 0,
                            incoming: p.flags.contains('I'),
                        });
                    }
                }
            }
        }
        peers.sort_by(|a, b| {
            b.downloaded_bytes
                .cmp(&a.downloaded_bytes)
                .then_with(|| a.addr.cmp(&b.addr))
        });
        peers.truncate(60);

        let mut trackers = Vec::new();
        if let Ok(resp) = trackers_res {
            if resp.status().is_success() {
                if let Ok(list) = resp.json::<Vec<QbTrackerEntry>>().await {
                    for t in list {
                        if t.url.is_empty() || t.url.starts_with("**") {
                            continue;
                        }
                        let st = match t.status {
                            2 => "正常",
                            3 => "更新中",
                            4 => "异常",
                            _ => "待命",
                        };
                        let cnt = t.num_seeds.max(t.num_peers).max(0);
                        trackers.push(format!("{} ({st} · {cnt} 节点)", t.url));
                    }
                }
            }
        }

        let mut files = Vec::new();
        if let Ok(resp) = files_res {
            if resp.status().is_success() {
                if let Ok(list) = resp.json::<Vec<QbFileEntry>>().await {
                    for (idx, f) in list.into_iter().enumerate() {
                        let size_bytes = clamp_u64(f.size);
                        let progress_bytes =
                            ((size_bytes as f64) * f.progress.clamp(0.0, 1.0)) as u64;
                        let file_id = f.index.and_then(|v| usize::try_from(v).ok()).unwrap_or(idx);
                        files.push(TorrentFileItem {
                            id: file_id,
                            path: f.name,
                            size_bytes,
                            progress_bytes,
                            included: f.priority > 0,
                        });
                    }
                }
            }
        }

        let (pieces_total, pieces_have, piece_buckets) = match pieces_res {
            Ok(resp) if resp.status().is_success() => resp
                .json::<Vec<i32>>()
                .await
                .map(|s| bucket_qb_piece_states(&s, 96))
                .unwrap_or((0, 0, Vec::new())),
            _ => (0, 0, Vec::new()),
        };

        let total_bytes = if info.size > 0 {
            clamp_u64(info.size)
        } else {
            clamp_u64(info.total_size)
        };
        let progress_bytes =
            ((total_bytes as f64) * f64::from(info.progress.clamp(0.0, 1.0))) as u64;
        let num_seeds = clamp_u32(info.num_seeds);
        let num_leechs = clamp_u32(info.num_leechs);
        let num_complete = clamp_u32(info.num_complete);
        let num_incomplete = clamp_u32(info.num_incomplete);

        Ok(TorrentDetailSnapshot {
            hash: info.hash,
            name: info.name,
            state: info.state,
            total_bytes,
            progress_bytes,
            peer_breakdown: PeerBreakdown {
                live: num_seeds.saturating_add(num_leechs),
                connecting: 0,
                queued: 0,
                seen: num_complete.saturating_add(num_incomplete),
                live_tcp,
                live_utp,
                live_seeders: num_seeds,
            },
            peers,
            trackers,
            files,
            pieces_total,
            pieces_have,
            piece_buckets,
        })
    }

    async fn update_torrent_files(
        &self,
        cfg: &LightingConfig,
        hash: &str,
        only_files: Vec<usize>,
    ) -> Result<(), String> {
        if only_files.is_empty() {
            return Err("至少需要勾选 1 个文件".to_string());
        }
        let target = hash.trim();
        let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
        let resp = self
            .http
            .get(format!("{base}/api/v2/torrents/files"))
            .query(&[("hash", target)])
            .timeout(QB_API_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("无法获取 qB 文件列表: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("获取 qB 文件列表失败: HTTP {}", resp.status()));
        }
        let list: Vec<QbFileEntry> = resp
            .json()
            .await
            .map_err(|e| format!("解析 qB 文件列表失败: {e}"))?;
        let keep: HashSet<usize> = only_files.into_iter().collect();
        let mut include_ids = Vec::new();
        let mut exclude_ids = Vec::new();
        for (idx, f) in list.into_iter().enumerate() {
            let fid = f.index.and_then(|v| usize::try_from(v).ok()).unwrap_or(idx);
            if keep.contains(&fid) {
                include_ids.push(fid.to_string());
            } else {
                exclude_ids.push(fid.to_string());
            }
        }
        if !include_ids.is_empty() {
            let joined = include_ids.join("|");
            let r = self
                .http
                .post(format!("{base}/api/v2/torrents/filePrio"))
                .form(&[("hash", target), ("id", joined.as_str()), ("priority", "1")])
                .timeout(QB_API_TIMEOUT)
                .send()
                .await
                .map_err(|e| format!("更新勾选文件失败: {e}"))?;
            if !r.status().is_success() {
                return Err(format!("更新勾选文件失败: HTTP {}", r.status()));
            }
        }
        if !exclude_ids.is_empty() {
            let joined = exclude_ids.join("|");
            let r = self
                .http
                .post(format!("{base}/api/v2/torrents/filePrio"))
                .form(&[("hash", target), ("id", joined.as_str()), ("priority", "0")])
                .timeout(QB_API_TIMEOUT)
                .send()
                .await
                .map_err(|e| format!("跳过未勾选文件失败: {e}"))?;
            if !r.status().is_success() {
                return Err(format!("跳过未勾选文件失败: HTTP {}", r.status()));
            }
        }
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
            Some("2097152")
        );
        assert!(!sync_qb_upload_limit(&cfg).unwrap());

        assert!(sync_qb_interface(&cfg, "{GUID-123}", "Ethernet").unwrap());
        assert_eq!(read_qb_bound_interface(&cfg).as_deref(), Some("Ethernet"));
    }

    #[test]
    fn qb_v5_metadl_negative_sentinel_fields_deserialize_cleanly() {
        let raw = r#"[{
            "hash": "abc123",
            "name": "The.Dark.Knight.2008.2160p",
            "category": "movies",
            "size": 0,
            "total_size": -1,
            "progress": 0,
            "dlspeed": 0,
            "upspeed": 0,
            "eta": 8640000,
            "state": "metaDL",
            "num_seeds": -1,
            "num_complete": -1,
            "num_leechs": 0,
            "num_incomplete": -1,
            "seeding_time": -1
        }]"#;
        let parsed: Vec<QbTorrentInfo> = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(clamp_u64(parsed[0].total_size), 0);
        assert_eq!(clamp_u32(parsed[0].num_seeds), 0);
        assert_eq!(clamp_u64(parsed[0].seeding_time), 0);
    }

    #[test]
    fn sync_qb_categories_preserves_utf8_chinese_media_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = LightingConfig::default_for_dir(dir.path().to_path_buf());
        cfg.movies_dir = PathBuf::from(r"D:\电影");
        cfg.tv_dir = PathBuf::from(r"D:\电视剧");
        sync_qb_categories(&cfg).unwrap();

        let raw = std::fs::read_to_string(qbittorrent_categories_path(&cfg)).unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(val["movies"]["save_path"], r"D:\电影");
        assert_eq!(val["tv"]["save_path"], r"D:\电视剧");
    }
}
