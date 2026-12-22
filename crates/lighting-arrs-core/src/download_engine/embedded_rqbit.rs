use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::DhtPersistenceConfig;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListenerMode,
    ListenerOptions, ManagedTorrent, PeerStatsFilter, PeerStatsFilterState, Session,
    SessionOptions, SessionPersistenceConfig, TorrentStatsState,
};
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::arr_bridge::{
    DownloadDeckSnapshot, DownloadTask, EngineHealthSummary, HealthCheckItem, PeerBreakdown,
    TorrentDetailSnapshot, TorrentFileItem, TorrentPeerItem,
};
use crate::disk_space::{probe_media_disk_space, DiskSpaceSummary};
use crate::download_engine::importer::{
    import_completed_download, notify_jellyfin_library_refresh, now_unix_ms, MetaStore, TaskMeta,
};
use crate::download_engine::{AddSource, DownloadBackend, DownloadEngineKind, EngineLogSink};
use crate::net_tuner::{list_network_adapters, recommend_physical_nic, NetworkAdapterInfo};
use crate::state::{LightingConfig, LogStream, ServiceState};
use crate::tracker_probe::resolve_doh_direct_ip_trackers;

const MAGNET_METADATA_TIMEOUT: Duration = Duration::from_secs(180);

/// Default public BitTorrent DHT bootstrap routers (host, port).
const DEFAULT_DHT_BOOTSTRAP_HOSTS: &[(&str, u16)] = &[
    ("router.bittorrent.com", 6881),
    ("dht.transmissionbt.com", 6881),
    ("router.utorrent.com", 6881),
    ("dht.aelitis.com", 6881),
];

/// Fallback direct-IP DHT bootstrap nodes (bypass DNS completely when DoH is unreachable).
const FALLBACK_DHT_BOOTSTRAP_IPS: &[&str] = &[
    "67.15.129.210:6881",
    "87.98.162.88:6881",
    "212.129.33.59:6881",
    "82.221.103.244:6881",
];

/// Curated high-uptime public UDP trackers (ngosang/trackerslist best + CN-friendly) appended to
/// every session to accelerate magnet metadata discovery & peer reachability over IPv4 & IPv6.
const DEFAULT_PUBLIC_UDP_TRACKERS: &[(&str, u16, &str)] = &[
    ("tracker.opentrackr.org", 1337, "/announce"),
    ("open.stealth.si", 80, "/announce"),
    ("tracker.torrent.eu.org", 451, "/announce"),
    ("exodus.desync.com", 6969, "/announce"),
    ("explodie.org", 6969, "/announce"),
    ("open.demonii.com", 1337, "/announce"),
    ("tracker.openbittorrent.com", 6969, "/announce"),
    ("opentracker.io", 6969, "/announce"),
    ("tracker.tiny-vps.com", 6969, "/announce"),
    ("tracker.moeking.me", 6969, "/announce"),
    ("tracker.theoks.net", 6969, "/announce"),
    ("tracker.skyts.net", 6969, "/announce"),
    ("p4p.arenabg.com", 1337, "/announce"),
    ("tracker.dler.org", 6969, "/announce"),
    ("bt1.archive.org", 6969, "/announce"),
    ("tracker.tryhackx.org", 6969, "/announce"),
];

/// Direct-IP fallback UDP trackers in case DoH is temporarily slow/unreachable.
const FALLBACK_PUBLIC_UDP_TRACKER_URLS: &[&str] = &[
    "udp://93.158.213.92:1337/announce",
    "udp://185.225.17.100:1337/announce",
];

/// Returns `true` if `ip` belongs to the RFC 2544 benchmark range `198.18.0.0/15`,
/// commonly used by Clash / Mihomo TUN Fake-IP DNS.
pub(crate) fn is_fake_ip_v4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 198 && (octets[1] & 0xfe) == 18
}

#[derive(Debug, Deserialize)]
struct DohResponse {
    #[serde(rename = "Answer", default)]
    answer: Vec<DohAnswer>,
}

#[derive(Debug, Deserialize)]
struct DohAnswer {
    #[serde(rename = "type", default)]
    rr_type: u16,
    #[serde(default)]
    data: String,
}

async fn query_doh_ipv4(client: &reqwest::Client, endpoint: &str, host: &str) -> Option<Ipv4Addr> {
    let url = format!("{endpoint}?name={host}&type=A");
    let resp = client
        .get(&url)
        .header("Accept", "application/dns-json")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: DohResponse = resp.json().await.ok()?;
    for ans in body.answer {
        if ans.rr_type == 1 {
            if let Ok(ip) = ans.data.trim().parse::<Ipv4Addr>() {
                if !is_fake_ip_v4(ip) && !ip.is_loopback() && !ip.is_unspecified() {
                    return Some(ip);
                }
            }
        }
    }
    None
}

async fn query_doh_ipv6(client: &reqwest::Client, endpoint: &str, host: &str) -> Option<Ipv6Addr> {
    let url = format!("{endpoint}?name={host}&type=AAAA");
    let resp = client
        .get(&url)
        .header("Accept", "application/dns-json")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: DohResponse = resp.json().await.ok()?;
    for ans in body.answer {
        if ans.rr_type == 28 {
            if let Ok(ip) = ans.data.trim().parse::<Ipv6Addr>() {
                if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast() {
                    return Some(ip);
                }
            }
        }
    }
    None
}

/// Resolves a hostname to a real (non-Fake-IP) IPv4 address.
///
/// When Windows system DNS returns a Clash/Mihomo Fake-IP (`198.18.0.0/15`), packets forced out
/// a physical NIC via `IP_UNICAST_IF` would be dropped by the home router. Falling back to
/// direct-IP DoH (`223.5.5.5` / `1.12.12.12`) bypasses Fake-IP DNS poisoning cleanly.
pub(crate) async fn resolve_real_ipv4(host: &str) -> Option<Ipv4Addr> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(ip) = trimmed.parse::<Ipv4Addr>() {
        return (!is_fake_ip_v4(ip)).then_some(ip);
    }

    if let Ok(addrs) = tokio::net::lookup_host((trimmed, 0)).await {
        for addr in addrs {
            if let IpAddr::V4(ip) = addr.ip() {
                if !is_fake_ip_v4(ip) && !ip.is_loopback() && !ip.is_unspecified() {
                    return Some(ip);
                }
            }
        }
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;

    if let Some(ip) = query_doh_ipv4(&client, "https://223.5.5.5/resolve", trimmed).await {
        return Some(ip);
    }
    query_doh_ipv4(&client, "https://1.12.12.12/resolve", trimmed).await
}

/// Resolves a hostname to real IPv4 and/or IPv6 addresses via direct-IP DoH (bypassing Fake-IP).
pub(crate) async fn resolve_real_ips(client: &reqwest::Client, host: &str) -> Vec<IpAddr> {
    let trimmed = host.trim().trim_matches(['[', ']']);
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) if !is_fake_ip_v4(v4) => vec![IpAddr::V4(v4)],
            IpAddr::V6(v6) if !v6.is_loopback() && !v6.is_unspecified() => vec![IpAddr::V6(v6)],
            _ => Vec::new(),
        };
    }

    let mut out = Vec::new();
    if let Ok(addrs) = tokio::net::lookup_host((trimmed, 0)).await {
        for addr in addrs {
            match addr.ip() {
                IpAddr::V4(v4)
                    if !is_fake_ip_v4(v4)
                        && !v4.is_loopback()
                        && !v4.is_unspecified()
                        && !out.iter().any(|x| matches!(x, IpAddr::V4(_))) =>
                {
                    out.push(IpAddr::V4(v4));
                }
                IpAddr::V6(v6)
                    if !v6.is_loopback()
                        && !v6.is_unspecified()
                        && !out.iter().any(|x| matches!(x, IpAddr::V6(_))) =>
                {
                    out.push(IpAddr::V6(v6));
                }
                _ => {}
            }
        }
    }

    let need_v4 = !out.iter().any(|x| matches!(x, IpAddr::V4(_)));
    let need_v6 = !out.iter().any(|x| matches!(x, IpAddr::V6(_)));

    let v4_fut = async {
        if !need_v4 {
            return None;
        }
        if let Some(ip) = query_doh_ipv4(client, "https://223.5.5.5/resolve", trimmed).await {
            return Some(ip);
        }
        query_doh_ipv4(client, "https://1.12.12.12/resolve", trimmed).await
    };
    let v6_fut = async {
        if !need_v6 {
            return None;
        }
        if let Some(ip) = query_doh_ipv6(client, "https://223.5.5.5/resolve", trimmed).await {
            return Some(ip);
        }
        query_doh_ipv6(client, "https://1.12.12.12/resolve", trimmed).await
    };

    let (v4, v6) = tokio::join!(v4_fut, v6_fut);
    if let Some(ip) = v4 {
        out.push(IpAddr::V4(ip));
    }
    if let Some(ip) = v6 {
        out.push(IpAddr::V6(ip));
    }
    out
}

fn format_udp_tracker_url(ip: IpAddr, port: u16, path: &str) -> Option<reqwest::Url> {
    let raw = match ip {
        IpAddr::V4(v4) => format!("udp://{v4}:{port}{path}"),
        IpAddr::V6(v6) => format!("udp://[{v6}]:{port}{path}"),
    };
    reqwest::Url::parse(&raw).ok()
}

/// Resolves DHT bootstrap nodes to direct IPv4:port strings (immune to Clash Fake-IP).
async fn resolve_dht_bootstrap_addrs() -> Vec<String> {
    let futs = DEFAULT_DHT_BOOTSTRAP_HOSTS
        .iter()
        .map(|&(host, port)| async move {
            resolve_real_ipv4(host)
                .await
                .map(|ip| format!("{ip}:{port}"))
        });
    let resolved: Vec<String> = futures_util::future::join_all(futs)
        .await
        .into_iter()
        .flatten()
        .collect();

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for addr in resolved
        .into_iter()
        .chain(FALLBACK_DHT_BOOTSTRAP_IPS.iter().map(|s| (*s).to_string()))
    {
        if seen.insert(addr.clone()) {
            out.push(addr);
        }
    }
    out
}

/// Resolves curated public UDP trackers to direct IPv4 + IPv6 `udp://<ip>:<port>/announce` URLs.
async fn resolve_default_public_trackers() -> HashSet<reqwest::Url> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let futs = DEFAULT_PUBLIC_UDP_TRACKERS
        .iter()
        .map(|&(host, port, path)| {
            let client_ref = &client;
            async move {
                let ips = resolve_real_ips(client_ref, host).await;
                ips.into_iter()
                    .filter_map(|ip| format_udp_tracker_url(ip, port, path))
                    .collect::<Vec<_>>()
            }
        });

    let mut out: HashSet<reqwest::Url> = futures_util::future::join_all(futs)
        .await
        .into_iter()
        .flatten()
        .collect();

    for doh_url in resolve_doh_direct_ip_trackers().await {
        if let Ok(u) = reqwest::Url::parse(&doh_url) {
            out.insert(u);
        }
    }

    for fallback in FALLBACK_PUBLIC_UDP_TRACKER_URLS {
        if let Ok(u) = reqwest::Url::parse(fallback) {
            out.insert(u);
        }
    }
    out
}

/// Rewrites any `udp://host:port/...` trackers embedded inside a magnet link to direct IPv4/IPv6 URLs
/// so they are never blackholed by Clash Fake-IP on a physical-NIC-bound socket.
async fn resolve_magnet_udp_trackers(magnet_uri: &str) -> Vec<String> {
    let Ok(magnet) = librqbit::Magnet::parse(magnet_uri) else {
        return Vec::new();
    };
    let udp_urls: Vec<reqwest::Url> = magnet
        .trackers
        .iter()
        .filter_map(|t| reqwest::Url::parse(t).ok())
        .filter(|u| u.scheme().eq_ignore_ascii_case("udp"))
        .take(16)
        .collect();

    if udp_urls.is_empty() {
        return Vec::new();
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let futs = udp_urls.into_iter().map(|u| {
        let client_ref = &client;
        async move {
            let Some(host) = u.host_str().map(str::to_string) else {
                return Vec::new();
            };
            let port = u.port().unwrap_or(80);
            let path = u.path().to_string();
            resolve_real_ips(client_ref, &host)
                .await
                .into_iter()
                .filter_map(|ip| format_udp_tracker_url(ip, port, &path).map(|url| url.to_string()))
                .collect::<Vec<_>>()
        }
    });
    futures_util::future::join_all(futs)
        .await
        .into_iter()
        .flatten()
        .collect()
}

#[derive(Debug, Clone)]
struct PendingMagnetTask {
    hash: String,
    title: String,
    category: String,
    incomplete_dir: PathBuf,
    cancel: CancellationToken,
    error: Option<String>,
}

/// Embedded pure-Rust BitTorrent backend powered by upstream Apache-2.0 `librqbit` 9.1.
///
/// Features:
/// - Lazy on-demand `Session` startup & full idle sleep (`Session::stop()` + drop)
/// - Portable JSON persistence under `<config_dir>/rqbit`
/// - Isolated incomplete downloads under `<downloads_dir>/incomplete/<hash>`
/// - Kernel-level Windows physical NIC binding (`IP_UNICAST_IF` / `IPV6_UNICAST_IF`)
/// - Clash / Mihomo Fake-IP bypass for DHT bootstrap & UDP trackers via direct-IP DoH
/// - Non-blocking magnet metadata resolution with live `metaDL` queue visibility
/// - Live upload rate limiting (`Limits::set_upload_bps`)
/// - Automatic stop-seeding on 100% completion + atomic/cross-device import to `movies_dir`/`tv_dir`
/// - Optional Jellyfin `POST /Library/Refresh` notification
pub struct EmbeddedRqbitBackend {
    session: Mutex<Option<Arc<Session>>>,
    state: RwLock<ServiceState>,
    active_nic: RwLock<Option<String>>,
    tracker_count: RwLock<usize>,
    meta_lock: Mutex<()>,
    watcher_cancel: Mutex<Option<CancellationToken>>,
    log_sink: RwLock<Option<EngineLogSink>>,
    pending_magnets: RwLock<HashMap<String, PendingMagnetTask>>,
}

impl Default for EmbeddedRqbitBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl EmbeddedRqbitBackend {
    pub fn new() -> Self {
        Self {
            session: Mutex::new(None),
            state: RwLock::new(ServiceState::Stopped),
            active_nic: RwLock::new(None),
            tracker_count: RwLock::new(0),
            meta_lock: Mutex::new(()),
            watcher_cancel: Mutex::new(None),
            log_sink: RwLock::new(None),
            pending_magnets: RwLock::new(HashMap::new()),
        }
    }

    pub async fn set_log_sink(&self, sink: EngineLogSink) {
        *self.log_sink.write().await = Some(sink);
    }

    async fn emit_log(&self, stream: LogStream, msg: impl Into<String>) {
        let text = msg.into();
        if let Some(sink) = self.log_sink.read().await.as_ref() {
            sink(stream, text);
        }
    }

    pub async fn active_bound_nic(&self) -> Option<String> {
        self.active_nic.read().await.clone()
    }

    fn meta_path(cfg: &LightingConfig) -> PathBuf {
        cfg.resolve_rqbit_config_dir().join("meta.json")
    }

    fn resolve_target_dir(cfg: &LightingConfig, category: &str) -> PathBuf {
        let is_tv = category.eq_ignore_ascii_case("tv");
        if is_tv && !cfg.tv_dir.as_os_str().is_empty() {
            return cfg.tv_dir.clone();
        }
        if !is_tv && !cfg.movies_dir.as_os_str().is_empty() {
            return cfg.movies_dir.clone();
        }
        if !cfg.movies_dir.as_os_str().is_empty() {
            return cfg.movies_dir.clone();
        }
        if !cfg.tv_dir.as_os_str().is_empty() {
            return cfg.tv_dir.clone();
        }
        cfg.resolve_downloads_dir()
    }

    fn upload_limit_bps(cfg: &LightingConfig) -> Option<NonZeroU32> {
        let bytes = cfg.upload_limit_kb.saturating_mul(1024);
        NonZeroU32::new(bytes)
    }

    /// Resolves which physical NIC name should be passed to `SessionOptions::bind_device_name`.
    fn resolve_effective_bind_nic(cfg: &LightingConfig) -> Option<String> {
        let adapters = list_network_adapters();
        if let Some(configured) = cfg
            .bound_nic
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(found) = adapters.iter().find(|a| {
                a.friendly_name == configured
                    || a.friendly_name.eq_ignore_ascii_case(configured)
                    || a.id.eq_ignore_ascii_case(configured)
            }) {
                return Some(found.friendly_name.clone());
            }
            warn!(
                configured_nic = configured,
                "configured physical NIC not currently active, falling back to auto-recommended physical NIC"
            );
        }
        recommend_physical_nic().map(|a| a.friendly_name)
    }

    /// Lazily initializes and returns the running `librqbit::Session`.
    async fn ensure_session(
        self: &Arc<Self>,
        cfg: &LightingConfig,
    ) -> Result<Arc<Session>, String> {
        let mut guard = self.session.lock().await;
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.clone());
        }

        *self.state.write().await = ServiceState::Starting;

        let rqbit_dir = cfg.resolve_rqbit_config_dir();
        let incomplete_dir = cfg.resolve_incomplete_dir();
        std::fs::create_dir_all(&rqbit_dir)
            .map_err(|e| format!("无法创建内置引擎状态目录 {}: {e}", rqbit_dir.display()))?;
        std::fs::create_dir_all(&incomplete_dir)
            .map_err(|e| format!("无法创建下载隔离目录 {}: {e}", incomplete_dir.display()))?;

        let bind_nic = Self::resolve_effective_bind_nic(cfg);
        let upload_bps = Self::upload_limit_bps(cfg);

        // Resolve real IPs for DHT bootstrap and public UDP trackers so Clash/Mihomo Fake-IP
        // (198.18.0.0/15) never blackholes sockets hard-bound to the physical NIC.
        let (bootstrap_addrs, default_trackers) = tokio::join!(
            resolve_dht_bootstrap_addrs(),
            resolve_default_public_trackers()
        );
        let tracker_count = default_trackers.len();

        let build_opts = |nic: Option<String>| SessionOptions {
            dht: Some(DhtSessionConfig {
                bootstrap_addrs: Some(bootstrap_addrs.clone()),
                persistence: Some(DhtPersistenceConfig {
                    dump_interval: Some(Duration::from_secs(60)),
                    config_filename: Some(rqbit_dir.join("dht.json")),
                }),
                ..Default::default()
            }),
            bind_device_name: nic,
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(rqbit_dir.clone()),
            }),
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpAndUtp,
                enable_upnp_port_forwarding: true,
                ..Default::default()
            }),
            connect: Some(librqbit::ConnectionOptions {
                enable_tcp: true,
                peer_opts: Some(librqbit::PeerConnectionOptions {
                    connect_timeout: Some(Duration::from_secs(4)),
                    read_write_timeout: Some(Duration::from_secs(90)),
                    keep_alive_interval: Some(Duration::from_secs(45)),
                    max_request_window: Some(512),
                }),
                ..Default::default()
            }),
            encryption: librqbit::EncryptionMode::Prefer,
            peer_limit: Some(300),
            runtime_worker_threads: Some(16),
            ratelimits: LimitsConfig {
                upload_bps,
                download_bps: None,
            },
            trackers: default_trackers.clone(),
            client_name_and_version: Some("LightingArrs/1.2".to_string()),
            ..Default::default()
        };

        let (session, effective_nic) = match Session::new_with_opts(
            incomplete_dir.clone(),
            build_opts(bind_nic.clone()),
        )
        .await
        {
            Ok(s) => (s, bind_nic),
            Err(e) if bind_nic.is_some() => {
                let attempted = bind_nic.unwrap_or_default();
                let warn_msg = format!(
                    "[rqbit] 绑定物理网卡「{attempted}」初始化失败 ({e:#})，回退至系统默认路由启动。"
                );
                warn!("{warn_msg}");
                self.emit_log(LogStream::Stderr, warn_msg).await;
                let s = Session::new_with_opts(incomplete_dir.clone(), build_opts(None))
                    .await
                    .map_err(|err| format!("启动内置 BT 引擎失败: {err:#}"))?;
                (s, None)
            }
            Err(e) => {
                *self.state.write().await = ServiceState::Stopped;
                return Err(format!("启动内置 BT 引擎失败: {e:#}"));
            }
        };

        *guard = Some(session.clone());
        *self.active_nic.write().await = effective_nic.clone();
        *self.tracker_count.write().await = tracker_count;
        *self.state.write().await = ServiceState::Running;
        drop(guard);

        let nic_desc = effective_nic
            .as_deref()
            .map(|n| format!("物理网卡「{n}」"))
            .unwrap_or_else(|| "默认路由".to_string());
        let up_desc = if cfg.upload_limit_kb > 0 {
            format!("{} KB/s", cfg.upload_limit_kb)
        } else {
            "不限速".to_string()
        };
        let msg = format!(
            "[rqbit] 内置 BT 引擎已唤醒 · 绑定: {nic_desc} · 加密: MSE/PE(Prefer) · 节点上限: 300 / 管线 512 · 直连节点: {} DHT / {tracker_count} UDP Tracker · 上传上限: {up_desc}",
            bootstrap_addrs.len()
        );
        info!("{msg}");
        self.emit_log(LogStream::Stdout, msg).await;

        self.spawn_completion_watcher(session.clone(), cfg.clone())
            .await;

        Ok(session)
    }

    async fn spawn_completion_watcher(
        self: &Arc<Self>,
        session: Arc<Session>,
        cfg: LightingConfig,
    ) {
        let mut cancel_guard = self.watcher_cancel.lock().await;
        if let Some(prev) = cancel_guard.take() {
            prev.cancel();
        }
        let token = CancellationToken::new();
        *cancel_guard = Some(token.clone());
        drop(cancel_guard);

        let backend = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(3));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut in_progress_imports: HashSet<String> = HashSet::new();

            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = ticker.tick() => {
                        backend
                            .poll_completed_torrents(&session, &cfg, &mut in_progress_imports)
                            .await;
                    }
                }
            }
        });
    }

    async fn poll_completed_torrents(
        self: &Arc<Self>,
        session: &Arc<Session>,
        cfg: &LightingConfig,
        in_progress: &mut HashSet<String>,
    ) {
        let finished_handles: Vec<(String, Arc<ManagedTorrent>)> = session.with_torrents(|iter| {
            let mut out = Vec::new();
            for (_, handle) in iter {
                let stats = handle.stats();
                if stats.finished && stats.total_bytes > 0 {
                    out.push((
                        handle.info_hash().as_string().to_ascii_lowercase(),
                        handle.clone(),
                    ));
                }
            }
            out
        });

        if finished_handles.is_empty() {
            return;
        }

        let meta_path = Self::meta_path(cfg);
        for (hash, handle) in finished_handles {
            if in_progress.contains(&hash) {
                continue;
            }

            let meta_opt = {
                let _lock = self.meta_lock.lock().await;
                let store = MetaStore::load(&meta_path);
                store.get(&hash).cloned()
            };

            let Some(meta) = meta_opt else {
                if !handle.is_paused() {
                    let _ = session.pause(&handle).await;
                }
                continue;
            };

            if meta.moved {
                if !handle.is_paused() {
                    let _ = session.pause(&handle).await;
                }
                continue;
            }

            in_progress.insert(hash.clone());

            // 1. Stop seeding immediately (public BT rule: zero background seeding)
            if !handle.is_paused() {
                if let Err(e) = session.pause(&handle).await {
                    warn!(hash = %hash, error = %e, "failed to pause completed torrent before import");
                } else {
                    self.emit_log(
                        LogStream::Stdout,
                        format!("[rqbit] 下载 100% 完成，已自动停种: {}", meta.title),
                    )
                    .await;
                }
            }

            // 2. Move payload from incomplete_dir into movies_dir / tv_dir
            let src_dir = if meta.incomplete_dir.exists() {
                meta.incomplete_dir.clone()
            } else {
                handle.output_folder().to_path_buf()
            };
            let target_dir = if !meta.target_dir.as_os_str().is_empty() {
                meta.target_dir.clone()
            } else {
                Self::resolve_target_dir(cfg, &meta.category)
            };

            match import_completed_download(&src_dir, &target_dir).await {
                Ok(dest_path) => {
                    {
                        let _lock = self.meta_lock.lock().await;
                        let mut store = MetaStore::load(&meta_path);
                        if let Some(entry) = store.get_mut(&hash) {
                            entry.moved = true;
                            entry.finished_at_ms = Some(now_unix_ms());
                            entry.imported_path = Some(dest_path.clone());
                        }
                        if let Err(e) = store.save_atomic(&meta_path) {
                            warn!(hash = %hash, error = %e, "failed to save meta.json after import");
                        }
                    }

                    self.emit_log(
                        LogStream::Stdout,
                        format!(
                            "[importer] 已原子入库至影库: {} -> {}",
                            meta.title,
                            dest_path.display()
                        ),
                    )
                    .await;

                    // 3. Notify local Jellyfin Server asynchronously (best-effort, 3s timeout)
                    if !cfg.jellyfin_api_key.trim().is_empty() {
                        let port = cfg.ports.jellyfin;
                        let key = cfg.jellyfin_api_key.clone();
                        let backend_clone = Arc::clone(self);
                        tokio::spawn(async move {
                            match notify_jellyfin_library_refresh(port, &key).await {
                                Ok(()) => {
                                    backend_clone
                                        .emit_log(
                                            LogStream::Stdout,
                                            format!(
                                                "[jellyfin] 已自动触发媒体库刷新 (127.0.0.1:{port}/Library/Refresh)"
                                            ),
                                        )
                                        .await;
                                }
                                Err(e) => {
                                    warn!(error = %e, "Jellyfin library refresh warning");
                                    backend_clone
                                        .emit_log(
                                            LogStream::Stderr,
                                            format!(
                                                "[jellyfin] 自动刷新媒体库未成功（不影响本地文件）: {e}"
                                            ),
                                        )
                                        .await;
                                }
                            }
                        });
                    }
                }
                Err(e) => {
                    warn!(hash = %hash, error = %e, "failed to import completed download");
                    self.emit_log(
                        LogStream::Stderr,
                        format!(
                            "[importer] 入库失败（源文件已保留在隔离区）: {} — {e}",
                            meta.title
                        ),
                    )
                    .await;
                }
            }

            in_progress.remove(&hash);
        }
    }

    async fn stop_session_internal(&self, final_state: ServiceState) -> Result<(), String> {
        // Cancel any pending magnet metadata resolvers
        {
            let mut pending = self.pending_magnets.write().await;
            for (_, task) in pending.drain() {
                task.cancel.cancel();
            }
        }
        if let Some(cancel) = self.watcher_cancel.lock().await.take() {
            cancel.cancel();
        }
        let existing = self.session.lock().await.take();
        if let Some(sess) = existing {
            *self.state.write().await = ServiceState::Stopping;
            sess.stop().await;
            drop(sess);
            self.emit_log(
                LogStream::Stdout,
                match final_state {
                    ServiceState::Sleeping => {
                        "[rqbit] 内置 BT 引擎已进入休眠，已释放全部 Socket/DHT/文件句柄。"
                            .to_string()
                    }
                    _ => "[rqbit] 内置 BT 引擎已停止并释放资源。".to_string(),
                },
            )
            .await;
        }
        *self.state.write().await = final_state;
        Ok(())
    }

    pub async fn stop(&self) -> Result<(), String> {
        self.stop_session_internal(ServiceState::Stopped).await
    }

    pub async fn restart(self: &Arc<Self>, cfg: &LightingConfig) -> Result<(), String> {
        self.stop_session_internal(ServiceState::Stopped).await?;
        let _ = self.ensure_session(cfg).await?;
        Ok(())
    }
}

/// Computes a deterministic isolated sub-folder name for a torrent before adding it.
fn derive_task_subfolder(source: &AddSource) -> String {
    match source {
        AddSource::Magnet(uri) => {
            if let Ok(magnet) = librqbit::Magnet::parse(uri) {
                if let Some(id20) = magnet.as_id20() {
                    return id20.as_string().to_ascii_lowercase();
                }
            }
            format!("magnet-{}", now_unix_ms())
        }
        AddSource::TorrentBytes(bytes) => {
            if let Ok(parsed) = librqbit::torrent_from_bytes(bytes) {
                return parsed.info_hash.as_string().to_ascii_lowercase();
            }
            format!("torrent-{}", now_unix_ms())
        }
        AddSource::HttpUrl(_) => format!("url-{}", now_unix_ms()),
    }
}

/// Maps `librqbit` `TorrentStats` + persisted `TaskMeta` to the unified `DownloadTask` contract.
pub(crate) fn map_stats_to_download_task(
    hash: String,
    fallback_name: String,
    stats: &librqbit::TorrentStats,
    meta: Option<&TaskMeta>,
) -> DownloadTask {
    let total = stats.total_bytes;
    let progress = if stats.finished && total > 0 {
        1.0
    } else if total > 0 {
        (stats.progress_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let (dlspeed_bps, upspeed_bps, seeds) = match stats.live.as_ref() {
        Some(live) => {
            let dl = live.download_speed.as_bytes();
            let up = live.upload_speed.as_bytes();
            let peers = if live.snapshot.peer_stats.live_seeders > 0 {
                live.snapshot.peer_stats.live_seeders
            } else {
                live.snapshot.peer_stats.live
            };
            (dl, up, peers)
        }
        None => (0, 0, 0),
    };

    let eta_secs = if stats.finished {
        0
    } else if dlspeed_bps > 0 && total > stats.progress_bytes {
        ((total - stats.progress_bytes) / dlspeed_bps) as i64
    } else {
        -1
    };

    let paused = matches!(
        stats.state,
        TorrentStatsState::Paused | TorrentStatsState::Initializing { paused: true }
    );

    let state = if stats.finished {
        if meta.is_some_and(|m| m.moved) {
            "completed".to_string()
        } else if paused {
            "pausedUP".to_string()
        } else {
            "uploading".to_string()
        }
    } else {
        match stats.state {
            TorrentStatsState::Initializing { paused: true } => "pausedDL".to_string(),
            TorrentStatsState::Initializing { paused: false } => "metaDL".to_string(),
            TorrentStatsState::Live => {
                if dlspeed_bps > 0 {
                    "downloading".to_string()
                } else {
                    "stalledDL".to_string()
                }
            }
            TorrentStatsState::Paused => "pausedDL".to_string(),
            TorrentStatsState::Error => "error".to_string(),
        }
    };

    let name = if !fallback_name.trim().is_empty() {
        fallback_name
    } else {
        meta.map(|m| m.title.clone())
            .unwrap_or_else(|| hash.clone())
    };
    let category = meta
        .map(|m| m.category.clone())
        .unwrap_or_else(|| "movies".to_string());

    DownloadTask {
        hash,
        name,
        category,
        size_bytes: total,
        progress,
        dlspeed_bps,
        upspeed_bps,
        eta_secs,
        state,
        paused,
        seeds,
        seeding_time_secs: 0,
    }
}

#[async_trait]
impl DownloadBackend for Arc<EmbeddedRqbitBackend> {
    fn kind(&self) -> DownloadEngineKind {
        DownloadEngineKind::EmbeddedRqbit
    }

    async fn snapshot(&self, cfg: &LightingConfig) -> DownloadDeckSnapshot {
        let disk = probe_media_disk_space(&cfg.movies_dir, &cfg.tv_dir);
        let session = { self.session.lock().await.clone() };
        let Some(sess) = session else {
            let active_nic = self
                .active_nic
                .read()
                .await
                .clone()
                .or_else(|| cfg.bound_nic.clone());
            let health = build_embedded_health_summary(
                false,
                active_nic.as_deref(),
                0,
                0,
                &PeerBreakdown::default(),
                &[],
                &disk,
                cfg.upload_limit_kb,
            );
            return DownloadDeckSnapshot {
                online: false,
                active_nic,
                encryption_mode: "Prefer".to_string(),
                upload_limit_kb: cfg.upload_limit_kb,
                disk,
                health,
                ..Default::default()
            };
        };

        let meta_store = {
            let _lock = self.meta_lock.lock().await;
            MetaStore::load(&EmbeddedRqbitBackend::meta_path(cfg))
        };

        let (mut tasks, peer_breakdown) = sess.with_torrents(|iter| {
            let mut list = Vec::new();
            let mut pb = PeerBreakdown::default();
            for (_, handle) in iter {
                let hash = handle.info_hash().as_string().to_ascii_lowercase();
                let stats = handle.stats();
                if let Some(live) = stats.live.as_ref() {
                    let ps = &live.snapshot.peer_stats;
                    pb.live = pb.live.saturating_add(ps.live);
                    pb.connecting = pb.connecting.saturating_add(ps.connecting);
                    pb.queued = pb.queued.saturating_add(ps.queued);
                    pb.seen = pb.seen.saturating_add(ps.seen);
                    pb.live_tcp = pb.live_tcp.saturating_add(ps.live_tcp);
                    pb.live_utp = pb.live_utp.saturating_add(ps.live_utp);
                    pb.live_seeders = pb.live_seeders.saturating_add(ps.live_seeders);
                }
                let meta = meta_store.get(&hash);
                let fallback_name = handle
                    .name()
                    .filter(|n| !n.trim().is_empty())
                    .or_else(|| meta.map(|m| m.title.clone()))
                    .unwrap_or_else(|| hash.clone());
                list.push(map_stats_to_download_task(
                    hash,
                    fallback_name,
                    &stats,
                    meta,
                ));
            }
            (list, pb)
        });

        let seen_hashes: HashSet<String> = tasks.iter().map(|t| t.hash.clone()).collect();

        // Also surface magnets currently resolving metadata in the background so users see
        // immediate feedback in the Download Queue ("metaDL") instead of an empty list.
        {
            let pending = self.pending_magnets.read().await;
            for task in pending.values() {
                if seen_hashes.contains(&task.hash) {
                    continue;
                }
                let display_name = match &task.error {
                    Some(err) => format!("{} [{}]", task.title, err),
                    None => task.title.clone(),
                };
                tasks.push(DownloadTask {
                    hash: task.hash.clone(),
                    name: display_name,
                    category: task.category.clone(),
                    size_bytes: 0,
                    progress: 0.0,
                    dlspeed_bps: 0,
                    upspeed_bps: 0,
                    eta_secs: -1,
                    state: if task.error.is_some() {
                        "error".to_string()
                    } else {
                        "metaDL".to_string()
                    },
                    paused: false,
                    seeds: 0,
                    seeding_time_secs: 0,
                });
            }
        }

        let total_down: u64 = tasks
            .iter()
            .fold(0u64, |acc, t| acc.saturating_add(t.dlspeed_bps));
        let total_up: u64 = tasks
            .iter()
            .fold(0u64, |acc, t| acc.saturating_add(t.upspeed_bps));

        tasks.sort_by(|a, b| {
            let a_incomplete = a.progress < 0.9999;
            let b_incomplete = b.progress < 0.9999;
            b_incomplete
                .cmp(&a_incomplete)
                .then_with(|| a.paused.cmp(&b.paused))
                .then_with(|| b.dlspeed_bps.cmp(&a.dlspeed_bps))
                .then_with(|| a.name.cmp(&b.name))
        });

        let dht_nodes = sess
            .get_dht()
            .map(|d| d.with_routing_tables(|v4, v6| v4.len() + v6.len()))
            .unwrap_or(0);
        let tracker_count = *self.tracker_count.read().await;
        let active_nic = self.active_nic.read().await.clone();
        let health = build_embedded_health_summary(
            true,
            active_nic.as_deref(),
            dht_nodes,
            tracker_count,
            &peer_breakdown,
            &tasks,
            &disk,
            cfg.upload_limit_kb,
        );

        DownloadDeckSnapshot {
            online: true,
            down_bps: total_down,
            up_bps: total_up,
            tasks,
            peer_breakdown,
            dht_nodes,
            tracker_count,
            active_nic,
            encryption_mode: "Prefer".to_string(),
            upload_limit_kb: cfg.upload_limit_kb,
            disk,
            health,
        }
    }

    async fn add_task(
        &self,
        cfg: &LightingConfig,
        source: AddSource,
        title: &str,
        category: &str,
    ) -> Result<String, String> {
        let session = self.ensure_session(cfg).await?;
        let cat = if category.eq_ignore_ascii_case("tv") {
            "tv"
        } else {
            "movies"
        };

        let sub_folder = derive_task_subfolder(&source);
        let incomplete_dir = cfg.resolve_incomplete_dir().join(&sub_folder);
        std::fs::create_dir_all(&incomplete_dir)
            .map_err(|e| format!("创建任务隔离目录失败: {e}"))?;

        let target_dir = EmbeddedRqbitBackend::resolve_target_dir(cfg, cat);
        let clean_title = if title.trim().is_empty() {
            sub_folder.clone()
        } else {
            title.trim().to_string()
        };

        // Fast path: raw .torrent bytes already contain full metadata, so add_torrent returns
        // immediately without waiting on DHT/peer metadata exchange.
        if let AddSource::TorrentBytes(bytes) = source {
            let opts = AddTorrentOptions {
                paused: false,
                overwrite: true,
                output_folder: Some(incomplete_dir.display().to_string()),
                ..Default::default()
            };
            let resp = session
                .add_torrent(AddTorrent::from_bytes(bytes), Some(opts))
                .await
                .map_err(|e| format!("内置 BT 引擎添加种子失败: {e:#}"))?;

            let (already_managed, handle) = match resp {
                AddTorrentResponse::Added(_, h) => (false, h),
                AddTorrentResponse::AlreadyManaged(_, h) => (true, h),
                AddTorrentResponse::ListOnly(_) => {
                    return Err("内部错误：任务处于只读列表模式".to_string());
                }
            };

            let hash = handle.info_hash().as_string().to_ascii_lowercase();
            let actual_incomplete = handle.output_folder().to_path_buf();
            {
                let _lock = self.meta_lock.lock().await;
                let meta_path = EmbeddedRqbitBackend::meta_path(cfg);
                let mut store = MetaStore::load(&meta_path);
                let existing_moved = store.get(&hash).map(|m| m.moved).unwrap_or(false);
                store.upsert(TaskMeta {
                    info_hash: hash.clone(),
                    title: clean_title.clone(),
                    category: cat.to_string(),
                    target_dir,
                    incomplete_dir: actual_incomplete,
                    moved: already_managed && existing_moved,
                    created_at_ms: now_unix_ms(),
                    finished_at_ms: None,
                    imported_path: None,
                });
                let _ = store.save_atomic(&meta_path);
            }

            self.emit_log(
                LogStream::Stdout,
                format!("[rqbit] 已添加种子文件任务 ({cat}) [{hash}]: {clean_title}"),
            )
            .await;

            return if already_managed {
                Ok(format!("任务已在内置 BT 引擎队列中 ({cat}): {clean_title}"))
            } else {
                Ok(format!(
                    "已推送种子文件至内置 BT 引擎 ({cat}): {clean_title}"
                ))
            };
        }

        // Async path for Magnet / HttpUrl: librqbit::Session::add_torrent awaits peer metadata
        // exchange before returning, so we register a live `metaDL` placeholder immediately and
        // resolve in the background (with Fake-IP-safe UDP trackers).
        let already_in_session = session.with_torrents(|iter| {
            for (_, h) in iter {
                if h.info_hash().as_string().eq_ignore_ascii_case(&sub_folder) {
                    return true;
                }
            }
            false
        });
        if already_in_session {
            return Ok(format!("任务已在内置 BT 引擎队列中 ({cat}): {clean_title}"));
        }

        let cancel = CancellationToken::new();
        {
            let mut pending = self.pending_magnets.write().await;
            if pending.contains_key(&sub_folder) {
                return Ok(format!(
                    "任务正在解析磁力元数据，请到下载队列查看 ({cat}): {clean_title}"
                ));
            }
            pending.insert(
                sub_folder.clone(),
                PendingMagnetTask {
                    hash: sub_folder.clone(),
                    title: clean_title.clone(),
                    category: cat.to_string(),
                    incomplete_dir: incomplete_dir.clone(),
                    cancel: cancel.clone(),
                    error: None,
                },
            );
        }

        {
            let _lock = self.meta_lock.lock().await;
            let meta_path = EmbeddedRqbitBackend::meta_path(cfg);
            let mut store = MetaStore::load(&meta_path);
            store.upsert(TaskMeta {
                info_hash: sub_folder.clone(),
                title: clean_title.clone(),
                category: cat.to_string(),
                target_dir: target_dir.clone(),
                incomplete_dir: incomplete_dir.clone(),
                moved: false,
                created_at_ms: now_unix_ms(),
                finished_at_ms: None,
                imported_path: None,
            });
            let _ = store.save_atomic(&meta_path);
        }

        self.emit_log(
            LogStream::Stdout,
            format!(
                "[rqbit] 已加入下载队列，正在解析磁力元数据 ({cat}) [{sub_folder}]: {clean_title}"
            ),
        )
        .await;

        let backend = Arc::clone(self);
        let cfg_owned = cfg.clone();
        let cat_owned = cat.to_string();
        let hash_key = sub_folder.clone();
        let title_owned = clean_title.clone();
        let raw_url = match source {
            AddSource::Magnet(u) | AddSource::HttpUrl(u) => u,
            AddSource::TorrentBytes(_) => unreachable!(),
        };

        tokio::spawn(async move {
            let extra_trackers = if raw_url.to_ascii_lowercase().starts_with("magnet:") {
                resolve_magnet_udp_trackers(&raw_url).await
            } else {
                Vec::new()
            };

            let opts = AddTorrentOptions {
                paused: false,
                overwrite: true,
                output_folder: Some(incomplete_dir.display().to_string()),
                trackers: (!extra_trackers.is_empty()).then_some(extra_trackers),
                ..Default::default()
            };

            let add_fut = session.add_torrent(AddTorrent::from_url(raw_url), Some(opts));
            let outcome = tokio::select! {
                _ = cancel.cancelled() => {
                    backend.emit_log(
                        LogStream::Stdout,
                        format!("[rqbit] 已取消元数据解析 [{hash_key}]: {title_owned}"),
                    ).await;
                    return;
                }
                res = tokio::time::timeout(MAGNET_METADATA_TIMEOUT, add_fut) => res,
            };

            match outcome {
                Ok(Ok(resp)) => {
                    if let Some(handle) = resp.into_handle() {
                        let real_hash = handle.info_hash().as_string().to_ascii_lowercase();
                        let actual_incomplete = handle.output_folder().to_path_buf();
                        {
                            let _lock = backend.meta_lock.lock().await;
                            let meta_path = EmbeddedRqbitBackend::meta_path(&cfg_owned);
                            let mut store = MetaStore::load(&meta_path);
                            if real_hash != hash_key {
                                store.remove(&hash_key);
                            }
                            let existing_moved =
                                store.get(&real_hash).map(|m| m.moved).unwrap_or(false);
                            store.upsert(TaskMeta {
                                info_hash: real_hash.clone(),
                                title: title_owned.clone(),
                                category: cat_owned.clone(),
                                target_dir,
                                incomplete_dir: actual_incomplete,
                                moved: existing_moved,
                                created_at_ms: now_unix_ms(),
                                finished_at_ms: None,
                                imported_path: None,
                            });
                            let _ = store.save_atomic(&meta_path);
                        }
                        backend.pending_magnets.write().await.remove(&hash_key);
                        backend
                            .emit_log(
                                LogStream::Stdout,
                                format!(
                                    "[rqbit] 磁力元数据解析完成，已开始下载 [{real_hash}]: {title_owned}"
                                ),
                            )
                            .await;
                    } else {
                        backend.pending_magnets.write().await.remove(&hash_key);
                    }
                }
                Ok(Err(e)) => {
                    let err_text = format!("解析失败: {e:#}");
                    warn!(hash = %hash_key, error = %err_text, "background magnet add failed");
                    if let Some(entry) = backend.pending_magnets.write().await.get_mut(&hash_key) {
                        entry.error = Some("元数据获取失败，可删除重试".to_string());
                    }
                    backend
                        .emit_log(
                            LogStream::Stderr,
                            format!(
                                "[rqbit] 磁力解析失败 [{hash_key}] ({title_owned}): {err_text}"
                            ),
                        )
                        .await;
                }
                Err(_) => {
                    let msg = "获取磁力元数据超时（3 分钟内未连上有效节点），可删除后换源重试";
                    warn!(hash = %hash_key, "magnet metadata resolution timed out");
                    if let Some(entry) = backend.pending_magnets.write().await.get_mut(&hash_key) {
                        entry.error = Some("元数据超时，可换源重试".to_string());
                    }
                    backend
                        .emit_log(
                            LogStream::Stderr,
                            format!("[rqbit] {msg} [{hash_key}]: {title_owned}"),
                        )
                        .await;
                }
            }
        });

        Ok(format!(
            "已加入下载队列，正在解析磁力元数据 ({cat}): {clean_title}"
        ))
    }

    async fn set_paused(
        &self,
        _cfg: &LightingConfig,
        hashes: &str,
        paused: bool,
    ) -> Result<(), String> {
        let session = { self.session.lock().await.clone() }
            .ok_or_else(|| "内置 BT 引擎当前处于休眠状态，请先唤醒后再控制队列。".to_string())?;

        let trimmed = hashes.trim();
        let targets: Vec<Arc<ManagedTorrent>> = if trimmed.eq_ignore_ascii_case("all") {
            session.with_torrents(|iter| {
                let mut out = Vec::new();
                for (_, h) in iter {
                    out.push(h.clone());
                }
                out
            })
        } else {
            let wanted: HashSet<String> = trimmed
                .split('|')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            session.with_torrents(|iter| {
                let mut out = Vec::new();
                for (_, h) in iter {
                    let h_str = h.info_hash().as_string().to_ascii_lowercase();
                    if wanted.contains(&h_str) {
                        out.push(h.clone());
                    }
                }
                out
            })
        };

        if targets.is_empty() && !trimmed.eq_ignore_ascii_case("all") {
            if self
                .pending_magnets
                .read()
                .await
                .contains_key(&trimmed.to_ascii_lowercase())
            {
                return Err("该任务正在解析磁力元数据，请稍候或直接删除取消。".to_string());
            }
            return Err(format!("未在内置引擎中找到任务: {trimmed}"));
        }

        for handle in targets {
            if paused {
                session
                    .pause(&handle)
                    .await
                    .map_err(|e| format!("暂停任务失败: {e:#}"))?;
            } else {
                session
                    .unpause(&handle)
                    .await
                    .map_err(|e| format!("恢复任务失败: {e:#}"))?;
            }
        }

        self.emit_log(
            LogStream::Stdout,
            format!(
                "[rqbit] 已{}任务 ({trimmed})",
                if paused { "暂停" } else { "恢复" }
            ),
        )
        .await;

        Ok(())
    }

    async fn delete_task(
        &self,
        cfg: &LightingConfig,
        hash: &str,
        delete_files: bool,
    ) -> Result<(), String> {
        let target_hash = hash.trim().to_ascii_lowercase();

        // Check pending magnet metadata queue first so users can cancel stuck magnets anytime
        if let Some(pending) = self.pending_magnets.write().await.remove(&target_hash) {
            pending.cancel.cancel();
            {
                let _lock = self.meta_lock.lock().await;
                let meta_path = EmbeddedRqbitBackend::meta_path(cfg);
                let mut store = MetaStore::load(&meta_path);
                store.remove(&target_hash);
                let _ = store.save_atomic(&meta_path);
            }
            if delete_files && pending.incomplete_dir.exists() {
                let _ = tokio::fs::remove_dir_all(&pending.incomplete_dir).await;
            }
            self.emit_log(
                LogStream::Stdout,
                format!("[rqbit] 已取消并移除待解析磁力任务 [{target_hash}]"),
            )
            .await;
            return Ok(());
        }

        let session = { self.session.lock().await.clone() }
            .ok_or_else(|| "内置 BT 引擎当前处于休眠状态，请先唤醒后再移除任务。".to_string())?;

        let torrent_id = session
            .with_torrents(|iter| {
                for (id, h) in iter {
                    if h.info_hash().as_string().eq_ignore_ascii_case(&target_hash) {
                        return Some(id);
                    }
                }
                None
            })
            .ok_or_else(|| format!("未在内置引擎中找到任务: {target_hash}"))?;

        session
            .delete(TorrentIdOrHash::Id(torrent_id), delete_files)
            .await
            .map_err(|e| format!("删除任务失败: {e:#}"))?;

        let removed_meta = {
            let _lock = self.meta_lock.lock().await;
            let meta_path = EmbeddedRqbitBackend::meta_path(cfg);
            let mut store = MetaStore::load(&meta_path);
            let removed = store.remove(&target_hash);
            let _ = store.save_atomic(&meta_path);
            removed
        };

        if delete_files {
            if let Some(meta) = removed_meta {
                if meta.incomplete_dir.exists() {
                    let _ = tokio::fs::remove_dir_all(&meta.incomplete_dir).await;
                }
            }
        }

        self.emit_log(
            LogStream::Stdout,
            format!(
                "[rqbit] 已移除任务 [{target_hash}]（{}本地文件）",
                if delete_files { "已删除" } else { "保留" }
            ),
        )
        .await;

        Ok(())
    }

    async fn apply_upload_limit(&self, cfg: &LightingConfig) -> Result<(), String> {
        let bps = EmbeddedRqbitBackend::upload_limit_bps(cfg);
        let session = { self.session.lock().await.clone() };
        if let Some(sess) = session {
            sess.ratelimits.set_upload_bps(bps);
            self.emit_log(
                LogStream::Stdout,
                format!("[rqbit] 已热更新全局上传限速: {} KB/s", cfg.upload_limit_kb),
            )
            .await;
        }
        Ok(())
    }

    async fn bind_interface(
        &self,
        cfg: &LightingConfig,
        adapter: &NetworkAdapterInfo,
    ) -> Result<String, String> {
        let mut updated_cfg = cfg.clone();
        updated_cfg.bound_nic = Some(adapter.friendly_name.clone());
        let was_running = { self.session.lock().await.is_some() };

        if was_running {
            self.restart(&updated_cfg).await?;
            Ok(format!(
                "已将内置 BT 引擎硬绑至物理网卡「{}」并热重启会话生效。",
                adapter.friendly_name
            ))
        } else {
            *self.active_nic.write().await = Some(adapter.friendly_name.clone());
            Ok(format!(
                "已保存物理网卡「{}」至配置，下次唤醒内置 BT 引擎自动硬绑生效。",
                adapter.friendly_name
            ))
        }
    }

    async fn wake(&self, cfg: &LightingConfig) -> Result<(), String> {
        let _ = self.ensure_session(cfg).await?;
        Ok(())
    }

    async fn sleep(&self, _cfg: &LightingConfig) -> Result<(), String> {
        self.stop_session_internal(ServiceState::Sleeping).await
    }

    async fn runtime_state(&self) -> ServiceState {
        self.state.read().await.clone()
    }

    async fn torrent_detail(
        &self,
        cfg: &LightingConfig,
        hash: &str,
    ) -> Result<TorrentDetailSnapshot, String> {
        let target_hash = hash.trim().to_ascii_lowercase();
        let session = { self.session.lock().await.clone() }
            .ok_or_else(|| "内置 BT 引擎当前处于休眠状态".to_string())?;

        let handle = session.with_torrents(|iter| {
            for (_, h) in iter {
                if h.info_hash().as_string().eq_ignore_ascii_case(&target_hash) {
                    return Some(h.clone());
                }
            }
            None
        });

        let Some(handle) = handle else {
            if let Some(pending) = self.pending_magnets.read().await.get(&target_hash) {
                return Ok(TorrentDetailSnapshot {
                    hash: pending.hash.clone(),
                    name: pending.title.clone(),
                    state: if pending.error.is_some() {
                        "error".to_string()
                    } else {
                        "metaDL".to_string()
                    },
                    ..Default::default()
                });
            }
            return Err(format!("未找到任务详情: {target_hash}"));
        };

        let stats = handle.stats();
        let meta_store = {
            let _lock = self.meta_lock.lock().await;
            MetaStore::load(&EmbeddedRqbitBackend::meta_path(cfg))
        };
        let task_meta = meta_store.get(&target_hash);
        let name = handle
            .name()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| task_meta.map(|m| m.title.clone()))
            .unwrap_or_else(|| target_hash.clone());
        let mapped =
            map_stats_to_download_task(target_hash.clone(), name.clone(), &stats, task_meta);

        let mut peer_breakdown = PeerBreakdown::default();
        let mut peers = Vec::new();
        if let Some(live_handle) = handle.live() {
            let agg = live_handle.stats_snapshot().peer_stats;
            peer_breakdown = PeerBreakdown {
                live: agg.live,
                connecting: agg.connecting,
                queued: agg.queued,
                seen: agg.seen,
                live_tcp: agg.live_tcp,
                live_utp: agg.live_utp,
                live_seeders: agg.live_seeders,
            };

            let snap = live_handle.per_peer_stats_snapshot(PeerStatsFilter {
                state: PeerStatsFilterState::All,
            });
            for (addr, ps) in snap.peers {
                if ps.state != "live" && ps.state != "connecting" && ps.counters.fetched_bytes == 0
                {
                    continue;
                }
                peers.push(TorrentPeerItem {
                    addr,
                    client: ps.client_name.unwrap_or_else(|| "未知客户端".to_string()),
                    conn_kind: ps
                        .conn_kind
                        .map(|k| k.to_string())
                        .unwrap_or_else(|| "—".to_string()),
                    state: ps.state.to_string(),
                    downloaded_bytes: ps.counters.fetched_bytes,
                    uploaded_bytes: ps.counters.uploaded_bytes,
                    errors: ps.counters.errors,
                    incoming: ps.counters.incoming_connections > 0,
                });
            }
            peers.sort_by(|a, b| {
                let a_live = a.state == "live";
                let b_live = b.state == "live";
                b_live
                    .cmp(&a_live)
                    .then_with(|| b.downloaded_bytes.cmp(&a.downloaded_bytes))
                    .then_with(|| a.addr.cmp(&b.addr))
            });
            peers.truncate(60);
        }

        let mut tracker_set: HashSet<String> = handle
            .shared()
            .trackers
            .iter()
            .map(|u| u.to_string())
            .collect();
        for u in session.trackers() {
            tracker_set.insert(u.to_string());
        }
        let mut trackers: Vec<String> = tracker_set.into_iter().collect();
        trackers.sort();

        let only_files_set: Option<HashSet<usize>> =
            handle.only_files().map(|v| v.into_iter().collect());
        let files = handle
            .with_metadata(|meta| {
                meta.file_infos
                    .iter()
                    .enumerate()
                    .map(|(id, fi)| TorrentFileItem {
                        id,
                        path: fi.relative_filename.display().to_string(),
                        size_bytes: fi.len,
                        progress_bytes: stats.file_progress.get(id).copied().unwrap_or(0),
                        included: only_files_set
                            .as_ref()
                            .map(|s| s.contains(&id))
                            .unwrap_or(true),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let (pieces_total, pieces_have, piece_buckets) =
            handle.piece_heatmap(96).unwrap_or((0, 0, Vec::new()));

        Ok(TorrentDetailSnapshot {
            hash: target_hash,
            name,
            state: mapped.state,
            total_bytes: stats.total_bytes,
            progress_bytes: stats.progress_bytes,
            peer_breakdown,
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
        _cfg: &LightingConfig,
        hash: &str,
        only_files: Vec<usize>,
    ) -> Result<(), String> {
        if only_files.is_empty() {
            return Err("至少需要勾选 1 个文件".to_string());
        }
        let target_hash = hash.trim().to_ascii_lowercase();
        let session = { self.session.lock().await.clone() }
            .ok_or_else(|| "内置 BT 引擎当前处于休眠状态".to_string())?;

        let handle = session
            .with_torrents(|iter| {
                for (_, h) in iter {
                    if h.info_hash().as_string().eq_ignore_ascii_case(&target_hash) {
                        return Some(h.clone());
                    }
                }
                None
            })
            .ok_or_else(|| format!("未在内置引擎中找到任务: {target_hash}"))?;

        let set: HashSet<usize> = only_files.into_iter().collect();
        session
            .update_only_files(&handle, &set)
            .await
            .map_err(|e| format!("更新勾选文件失败: {e:#}"))?;
        Ok(())
    }
}

fn format_gib(bytes: u64) -> String {
    let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gib >= 1024.0 {
        format!("{:.2} TB", gib / 1024.0)
    } else {
        format!("{gib:.1} GB")
    }
}

#[allow(clippy::too_many_arguments)]
fn build_embedded_health_summary(
    online: bool,
    active_nic: Option<&str>,
    dht_nodes: usize,
    tracker_count: usize,
    peers: &PeerBreakdown,
    tasks: &[DownloadTask],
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

    // 1. Physical NIC Anti-TUN binding
    if let Some(nic) = active_nic.filter(|s| !s.trim().is_empty()) {
        checks.push(HealthCheckItem {
            id: "nic".to_string(),
            level: "ok".to_string(),
            title: format!("物理网卡「{nic}」双层直连"),
            detail: "已通过 IP(V6)_UNICAST_IF + 本地 IP 显式绑定绕过 Clash/Mihomo TUN 虚拟网卡。"
                .to_string(),
            action_label: None,
            action_kind: None,
        });
    } else {
        elevate("warn");
        checks.push(HealthCheckItem {
            id: "nic".to_string(),
            level: "warn".to_string(),
            title: "未绑定物理网卡（存在代理回环风险）".to_string(),
            detail: "当前走系统默认路由，若开启了 TUN 代理可能导致 BT 流量绕行机场并降速。"
                .to_string(),
            action_label: Some("去绑定物理网卡".to_string()),
            action_kind: Some("engines".to_string()),
        });
    }

    // 2. MSE/PE Encryption + Upload PCDN Guard
    let up_text = if upload_limit_kb > 0 {
        format!("上行限速 {upload_limit_kb} KB/s，完播自动停种")
    } else {
        "当前未限速上行（建议设 200–500 KB/s 防 PCDN）".to_string()
    };
    checks.push(HealthCheckItem {
        id: "mse".to_string(),
        level: "ok".to_string(),
        title: "MSE/PE 协议加密已启用 (Prefer)".to_string(),
        detail: format!("优先 RC4 加密握手绕过运营商明文 BT 限速；{up_text}。"),
        action_label: None,
        action_kind: None,
    });

    // 3. Disk Free Space check (critical for 4K Blu-ray Remux)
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
                detail: "单部 4K 蓝光原盘通常需要 40–90 GB，请清理磁盘或更改影库入库目录。"
                    .to_string(),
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
                detail: "剩余不足 100 GB，下载整季 4K 剧集或大体积原盘前请注意留足余量。"
                    .to_string(),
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

    // 4. Online DHT/Tracker & Active Peer reachability check
    if online {
        let active_dl = tasks
            .iter()
            .filter(|t| !t.paused && t.progress < 0.9999)
            .count();
        if active_dl > 0 && peers.live == 0 {
            elevate("warn");
            checks.push(HealthCheckItem {
                id: "peers".to_string(),
                level: "warn".to_string(),
                title: format!(
                    "活动任务暂未连上节点（发现 {} / 连接中 {}）",
                    peers.seen, peers.connecting
                ),
                detail: format!(
                    "已加载 {tracker_count} 个 DoH 直连 Tracker、DHT 路由表 {dht_nodes} 节点；若超过 1 分钟仍无速度，可能是该资源冷门死种，建议换做种更高的版本。"
                ),
                action_label: Some("刷新队列".to_string()),
                action_kind: Some("refresh".to_string()),
            });
        } else {
            checks.push(HealthCheckItem {
                id: "dht".to_string(),
                level: "ok".to_string(),
                title: format!("DoH 直连 {tracker_count} Trackers · DHT {dht_nodes} 节点"),
                detail: format!(
                    "当前活跃 {} 节点（TCP {} / uTP {}），发现候选 {} 节点，免疫 Clash Fake-IP。",
                    peers.live, peers.live_tcp, peers.live_utp, peers.seen
                ),
                action_label: None,
                action_kind: None,
            });
        }
    } else {
        checks.push(HealthCheckItem {
            id: "sleep".to_string(),
            level: "ok".to_string(),
            title: "引擎深度休眠中（0 MB 内存占用）".to_string(),
            detail: "点击片源下载时会自动毫秒冷启并恢复直连节点，也可手动唤醒。".to_string(),
            action_label: Some("手动唤醒".to_string()),
            action_kind: Some("wake".to_string()),
        });
    }

    let nic_short = active_nic.unwrap_or("默认路由");
    let headline = match worst_level {
        "error" => "磁盘空间严重不足 · 请先清理或调整目录".to_string(),
        "warn" => {
            if let Some(first_warn) = checks.iter().find(|c| c.level == "warn") {
                first_warn.title.clone()
            } else {
                format!("{nic_short} · 存在提醒项")
            }
        }
        "idle" => format!("深度休眠 (0 MB) · {nic_short} · MSE/PE 就绪"),
        _ => format!("{nic_short} 直连 · MSE/PE 已加密 · 健康"),
    };

    EngineHealthSummary {
        level: worst_level.to_string(),
        headline,
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use librqbit::TorrentStats;

    #[test]
    fn detects_clash_fake_ip_range() {
        assert!(is_fake_ip_v4(Ipv4Addr::new(198, 18, 0, 1)));
        assert!(is_fake_ip_v4(Ipv4Addr::new(198, 18, 209, 230)));
        assert!(is_fake_ip_v4(Ipv4Addr::new(198, 19, 255, 254)));
        assert!(!is_fake_ip_v4(Ipv4Addr::new(198, 20, 0, 1)));
        assert!(!is_fake_ip_v4(Ipv4Addr::new(67, 15, 129, 210)));
        assert!(!is_fake_ip_v4(Ipv4Addr::new(192, 168, 5, 43)));
    }

    #[test]
    fn maps_torrent_stats_to_frontend_download_task_contract() {
        let stats = TorrentStats {
            state: TorrentStatsState::Paused,
            file_progress: vec![],
            error: None,
            progress_bytes: 500,
            uploaded_bytes: 0,
            total_bytes: 1000,
            finished: false,
            live: None,
        };
        let meta = TaskMeta {
            info_hash: "a".repeat(40),
            title: "Blade Runner 2049 2160p REMUX".to_string(),
            category: "movies".to_string(),
            target_dir: PathBuf::from("D:/Movies"),
            incomplete_dir: PathBuf::from("D:/Downloads/incomplete/aaa"),
            moved: false,
            created_at_ms: 0,
            finished_at_ms: None,
            imported_path: None,
        };
        let task = map_stats_to_download_task("a".repeat(40), String::new(), &stats, Some(&meta));
        assert_eq!(task.name, "Blade Runner 2049 2160p REMUX");
        assert_eq!(task.category, "movies");
        assert!((task.progress - 0.5).abs() < 0.001);
        assert!(task.paused);
        assert_eq!(task.state, "pausedDL");

        let finished_stats = TorrentStats {
            state: TorrentStatsState::Paused,
            file_progress: vec![],
            error: None,
            progress_bytes: 1000,
            uploaded_bytes: 0,
            total_bytes: 1000,
            finished: true,
            live: None,
        };
        let mut moved_meta = meta.clone();
        moved_meta.moved = true;
        let done_task = map_stats_to_download_task(
            "a".repeat(40),
            "Blade Runner 2049".to_string(),
            &finished_stats,
            Some(&moved_meta),
        );
        assert_eq!(done_task.state, "completed");
        assert_eq!(done_task.progress, 1.0);
        assert_eq!(done_task.eta_secs, 0);
    }

    #[test]
    fn derives_deterministic_subfolder_from_magnet() {
        let src = AddSource::Magnet(
            "magnet:?xt=urn:btih:3A9C7D14E5F802B19A6C4D8E2F107B3C9D5E1A44&dn=Test".to_string(),
        );
        assert_eq!(
            derive_task_subfolder(&src),
            "3a9c7d14e5f802b19a6c4d8e2f107b3c9d5e1a44"
        );
    }

    #[tokio::test]
    async fn embedded_backend_starts_lazily_and_sleeps_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = LightingConfig::default_for_dir(dir.path().to_path_buf());
        let backend = Arc::new(EmbeddedRqbitBackend::new());

        assert_eq!(backend.runtime_state().await, ServiceState::Stopped);
        let offline = backend.snapshot(&cfg).await;
        assert!(!offline.online);

        backend.wake(&cfg).await.unwrap();
        assert_eq!(backend.runtime_state().await, ServiceState::Running);
        let online = backend.snapshot(&cfg).await;
        assert!(online.online);
        assert!(online.tasks.is_empty());

        // On Windows with an active physical NIC, verify kernel-level BindDevice succeeded
        if let Some(rec) = recommend_physical_nic() {
            assert_eq!(
                backend.active_bound_nic().await.as_deref(),
                Some(rec.friendly_name.as_str()),
                "expected embedded librqbit session to bind to recommended physical NIC"
            );
        }

        // Verify non-blocking magnet add immediately surfaces a `metaDL` task and can be cancelled
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=TestMagnet";
        let add_msg = backend
            .add_task(
                &cfg,
                AddSource::Magnet(magnet.to_string()),
                "TestMagnet",
                "movies",
            )
            .await
            .unwrap();
        assert!(add_msg.contains("已加入下载队列"));

        let snap_with_pending = backend.snapshot(&cfg).await;
        assert_eq!(snap_with_pending.tasks.len(), 1);
        assert_eq!(snap_with_pending.tasks[0].state, "metaDL");
        assert_eq!(
            snap_with_pending.tasks[0].hash,
            "0123456789abcdef0123456789abcdef01234567"
        );

        backend
            .delete_task(&cfg, "0123456789abcdef0123456789abcdef01234567", true)
            .await
            .unwrap();
        let snap_after_cancel = backend.snapshot(&cfg).await;
        assert!(snap_after_cancel.tasks.is_empty());

        backend.apply_upload_limit(&cfg).await.unwrap();
        backend.sleep(&cfg).await.unwrap();
        assert_eq!(backend.runtime_state().await, ServiceState::Sleeping);
        let after_sleep = backend.snapshot(&cfg).await;
        assert!(!after_sleep.online);
    }
}
