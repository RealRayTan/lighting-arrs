//! Pre-download BitTorrent Swarm Health & Speed Probe (BEP 15 UDP Scrape + Announce Peer Probe).
//!
//! - Uses direct-IP DoH (`223.5.5.5` / `1.12.12.12`) to resolve top public UDP trackers to real
//!   IPv4 & IPv6 addresses, completely immune to Clash/Mihomo Fake-IP (`198.18.0.0/15`).
//! - Pins UDP probe sockets to the user's physical NIC on Windows so probes never loop into TUN.
//! - Runs BEP 15 batch scrape (`action=2`, up to 70 hashes per UDP packet) in ~0.4–1.2s to uncover
//!   live online seeders & leechers (exposing stale/inflated public indexer seeder counts).
//! - Runs lightweight passive BEP 15 announce (`action=1`, `num_want=80`) on top candidate hashes
//!   over IPv6 + IPv4 to detect domestic China IPv6 peers (`2409:` Mobile / `2408:` Unicom /
//!   `240e:` Telecom) before starting any download.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{OnceLock, RwLock as StdRwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::time::timeout;
use tracing::debug;

use crate::net_tuner::{list_network_adapters, recommend_physical_nic};
use crate::state::LightingConfig;

const BEP15_PROTOCOL_ID: u64 = 0x41727101980;
const ACTION_CONNECT: u32 = 0;
const ACTION_ANNOUNCE: u32 = 1;
const ACTION_SCRAPE: u32 = 2;

const MAX_SCRAPE_BATCH: usize = 70;
const MAX_PEER_PROBE_HASHES: usize = 16;
const UDP_CONNECT_TIMEOUT: Duration = Duration::from_millis(750);
const UDP_RECV_DEADLINE: Duration = Duration::from_millis(950);
const SINGLE_TRACKER_HARD_TIMEOUT: Duration = Duration::from_millis(1650);
const TRACKER_CACHE_TTL: Duration = Duration::from_secs(600);
const QB_DOH_CACHE_TTL: Duration = Duration::from_secs(1800);

/// High-uptime global + Asian/IPv6 public UDP trackers supporting BEP 15 Scrape & Announce.
const PROBE_TRACKER_HOSTS: &[(&str, u16)] = &[
    ("tracker.opentrackr.org", 1337),
    ("tracker.dler.org", 6969),
    ("tracker.qu.ax", 6969),
    ("open.stealth.si", 80),
    ("tracker.torrent.eu.org", 451),
    ("exodus.desync.com", 6969),
    ("explodie.org", 6969),
];

/// Curated 20+ global, Asian, and IPv6-capable public UDP trackers resolved via DoH into direct IPs
/// and injected into qBittorrent so physical-NIC binding never drops tracker announces into TUN Fake-IP.
const QB_PUBLIC_UDP_TRACKER_HOSTS: &[(&str, u16)] = &[
    ("tracker.opentrackr.org", 1337),
    ("tracker.dler.org", 6969),
    ("tracker2.dler.org", 80),
    ("open.stealth.si", 80),
    ("open.demonii.com", 1337),
    ("tracker.qu.ax", 6969),
    ("open.tracker.cl", 1337),
    ("tracker.torrent.eu.org", 451),
    ("exodus.desync.com", 6969),
    ("explodie.org", 6969),
    ("tracker.bittor.pw", 1337),
    ("tracker-udp.gbitt.info", 80),
    ("tracker.theoks.net", 6969),
    ("p4p.arenabg.com", 1337),
    ("tracker.tiny-vps.com", 6969),
    ("tracker.moeking.me", 6969),
    ("tracker.skyts.net", 6969),
    ("retracker01-msk-virt.corbina.net", 80),
    ("tracker.dump.cl", 6969),
    ("leet-tracker.moe", 1337),
];

/// Standard BitTorrent DHT bootstrap routers resolved via DoH so DHT cold-boots cleanly on physical NICs.
const QB_DHT_BOOTSTRAP_HOSTS: &[(&str, u16)] = &[
    ("dht.libtorrent.org", 25401),
    ("dht.transmissionbt.com", 6881),
    ("router.bittorrent.com", 6881),
];

/// Hardcoded direct-IP fallback endpoints when DoH is momentarily unreachable.
const FALLBACK_TRACKER_ADDRS: &[&str] = &[
    "93.158.213.92:1337",
    "211.75.205.188:6969",
    "151.242.104.187:80",
    "89.234.156.205:451",
    "208.83.20.20:6969",
    "23.157.120.14:6969",
];

const FALLBACK_DHT_NODES: &[&str] = &[
    "38.121.72.166:25401",
    "87.98.162.88:6881",
    "212.129.33.59:6881",
    "52.72.53.129:6881",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseProbeResult {
    pub info_hash: String,
    pub live_seeders: u32,
    pub live_leechers: u32,
    pub live_completed: u32,
    pub trackers_responded: u32,
    pub peer_probed: bool,
    pub sampled_peers: u32,
    pub ipv4_peers: u32,
    pub ipv6_peers: u32,
    pub cn_ipv6_peers: u32,
    pub cmcc_ipv6_peers: u32,
    pub speed_tier: String,
    pub speed_label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchProbeResponse {
    pub elapsed_ms: u64,
    pub trackers_queried: usize,
    pub trackers_responded: usize,
    pub results: HashMap<String, ReleaseProbeResult>,
}

#[derive(Debug, Clone)]
struct CachedTrackers {
    fetched_at: Instant,
    addrs: Vec<SocketAddr>,
}

static TRACKER_CACHE: OnceLock<StdRwLock<Option<CachedTrackers>>> = OnceLock::new();

#[derive(Debug, Clone)]
struct CachedStringList {
    fetched_at: Instant,
    items: Vec<String>,
}

static QB_TRACKER_URL_CACHE: OnceLock<StdRwLock<Option<CachedStringList>>> = OnceLock::new();
static QB_DHT_NODE_CACHE: OnceLock<StdRwLock<Option<CachedStringList>>> = OnceLock::new();

#[derive(Debug, Deserialize)]
struct DohAnswer {
    #[serde(rename = "type")]
    rr_type: u16,
    data: String,
}

#[derive(Debug, Deserialize)]
struct DohResponse {
    #[serde(rename = "Answer", default)]
    answer: Vec<DohAnswer>,
}

fn is_fake_ip_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 198 && (o[1] == 18 || o[1] == 19)
}

async fn query_doh_ips(client: &reqwest::Client, host: &str) -> Vec<IpAddr> {
    let mut out = Vec::new();
    for (qtype, rr_expected) in [("A", 1u16), ("AAAA", 28u16)] {
        for base in ["https://223.5.5.5/resolve", "https://1.12.12.12/resolve"] {
            let url = format!("{base}?name={host}&type={qtype}");
            let Ok(resp) = client.get(&url).send().await else {
                continue;
            };
            let Ok(parsed) = resp.json::<DohResponse>().await else {
                continue;
            };
            let mut found_any = false;
            for ans in parsed.answer {
                if ans.rr_type != rr_expected {
                    continue;
                }
                if let Ok(ip) = ans.data.trim().parse::<IpAddr>() {
                    match ip {
                        IpAddr::V4(v4)
                            if !is_fake_ip_v4(v4) && !v4.is_loopback() && !v4.is_unspecified() =>
                        {
                            out.push(IpAddr::V4(v4));
                            found_any = true;
                            break;
                        }
                        IpAddr::V6(v6)
                            if !v6.is_loopback()
                                && !v6.is_unspecified()
                                && !v6.is_unicast_link_local() =>
                        {
                            out.push(IpAddr::V6(v6));
                            found_any = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            if found_any {
                break;
            }
        }
    }
    out
}

async fn resolve_probe_trackers() -> Vec<SocketAddr> {
    let cache = TRACKER_CACHE.get_or_init(|| StdRwLock::new(None));
    if let Ok(guard) = cache.read() {
        if let Some(cached) = guard.as_ref() {
            if cached.fetched_at.elapsed() < TRACKER_CACHE_TTL && !cached.addrs.is_empty() {
                return cached.addrs.clone();
            }
        }
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let futs = PROBE_TRACKER_HOSTS.iter().map(|&(host, port)| {
        let c = &client;
        async move {
            query_doh_ips(c, host)
                .await
                .into_iter()
                .map(|ip| SocketAddr::new(ip, port))
                .collect::<Vec<_>>()
        }
    });

    let mut seen = HashSet::new();
    let mut addrs = Vec::new();
    for group in join_all(futs).await {
        for addr in group {
            if seen.insert(addr) {
                addrs.push(addr);
            }
        }
    }

    if addrs.is_empty() {
        for raw in FALLBACK_TRACKER_ADDRS {
            if let Ok(addr) = raw.parse::<SocketAddr>() {
                if seen.insert(addr) {
                    addrs.push(addr);
                }
            }
        }
    }

    if let Ok(mut guard) = cache.write() {
        *guard = Some(CachedTrackers {
            fetched_at: Instant::now(),
            addrs: addrs.clone(),
        });
    }
    addrs
}

fn format_udp_tracker_url(addr: SocketAddr, path: &str) -> String {
    let clean_path = if path.is_empty() {
        "/announce"
    } else if path.starts_with('/') {
        path
    } else {
        "/announce"
    };
    match addr {
        SocketAddr::V4(v4) => format!("udp://{}:{}{clean_path}", v4.ip(), v4.port()),
        SocketAddr::V6(v6) => format!("udp://[{}]:{}{clean_path}", v6.ip(), v6.port()),
    }
}

fn format_host_port(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V4(v4) => format!("{}:{}", v4.ip(), v4.port()),
        SocketAddr::V6(v6) => format!("[{}]:{}", v6.ip(), v6.port()),
    }
}

/// Resolves 20+ curated global, Asian, and IPv6 public UDP trackers via DoH (`223.5.5.5` / `1.12.12.12`)
/// into direct-IP `udp://.../announce` URLs so qBittorrent bound to a physical NIC bypasses TUN Fake-IP.
pub async fn resolve_doh_direct_ip_trackers() -> Vec<String> {
    let cache = QB_TRACKER_URL_CACHE.get_or_init(|| StdRwLock::new(None));
    if let Ok(guard) = cache.read() {
        if let Some(cached) = guard.as_ref() {
            if cached.fetched_at.elapsed() < QB_DOH_CACHE_TTL && !cached.items.is_empty() {
                return cached.items.clone();
            }
        }
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let futs = QB_PUBLIC_UDP_TRACKER_HOSTS.iter().map(|&(host, port)| {
        let c = &client;
        async move {
            query_doh_ips(c, host)
                .await
                .into_iter()
                .map(|ip| format_udp_tracker_url(SocketAddr::new(ip, port), "/announce"))
                .collect::<Vec<_>>()
        }
    });

    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    for group in join_all(futs).await {
        for url in group {
            if seen.insert(url.clone()) {
                urls.push(url);
            }
        }
    }

    if urls.is_empty() {
        for raw in FALLBACK_TRACKER_ADDRS {
            if let Ok(addr) = raw.parse::<SocketAddr>() {
                let u = format_udp_tracker_url(addr, "/announce");
                if seen.insert(u.clone()) {
                    urls.push(u);
                }
            }
        }
    }

    if let Ok(mut guard) = cache.write() {
        *guard = Some(CachedStringList {
            fetched_at: Instant::now(),
            items: urls.clone(),
        });
    }
    urls
}

/// Resolves BitTorrent DHT bootstrap routers via DoH into direct `ip:port` endpoints (plus domain fallback).
pub async fn resolve_doh_dht_bootstrap_nodes() -> Vec<String> {
    let cache = QB_DHT_NODE_CACHE.get_or_init(|| StdRwLock::new(None));
    if let Ok(guard) = cache.read() {
        if let Some(cached) = guard.as_ref() {
            if cached.fetched_at.elapsed() < QB_DOH_CACHE_TTL && !cached.items.is_empty() {
                return cached.items.clone();
            }
        }
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let futs = QB_DHT_BOOTSTRAP_HOSTS.iter().map(|&(host, port)| {
        let c = &client;
        async move {
            query_doh_ips(c, host)
                .await
                .into_iter()
                .map(|ip| format_host_port(SocketAddr::new(ip, port)))
                .collect::<Vec<_>>()
        }
    });

    let mut seen = HashSet::new();
    let mut nodes = Vec::new();
    for group in join_all(futs).await {
        for node in group {
            if seen.insert(node.clone()) {
                nodes.push(node);
            }
        }
    }

    if nodes.is_empty() {
        for raw in FALLBACK_DHT_NODES {
            let s = (*raw).to_string();
            if seen.insert(s.clone()) {
                nodes.push(s);
            }
        }
    }

    for &(host, port) in QB_DHT_BOOTSTRAP_HOSTS {
        let fallback_host = format!("{host}:{port}");
        if seen.insert(fallback_host.clone()) {
            nodes.push(fallback_host);
        }
    }

    if let Ok(mut guard) = cache.write() {
        *guard = Some(CachedStringList {
            fetched_at: Instant::now(),
            items: nodes.clone(),
        });
    }
    nodes
}

fn percent_decode_str(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode_tracker_url(input: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn parse_udp_tracker_domain(url: &str) -> Option<(String, u16, String)> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("udp://")
        .or_else(|| trimmed.strip_prefix("UDP://"))?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/announce"),
    };
    if authority.starts_with('[') {
        // Already an IPv6 literal
        return None;
    }
    let (host, port_str) = authority.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    if host.is_empty() || host.parse::<IpAddr>().is_ok() {
        return None;
    }
    Some((host.to_ascii_lowercase(), port, path.to_string()))
}

/// Inspects a magnet URI's `tr=` UDP domain trackers, resolves them via DoH (`223.5.5.5` / `1.12.12.12`)
/// into direct-IP `udp://` endpoints, and appends them to the magnet URI so custom trackers also
/// bypass Clash/Mihomo Fake-IP when qBittorrent is bound to a physical NIC.
pub async fn enrich_magnet_with_doh_trackers(magnet: &str) -> String {
    let trimmed = magnet.trim();
    let Some(q_idx) = trimmed.find('?') else {
        return trimmed.to_string();
    };
    let query = &trimmed[q_idx + 1..];
    let mut existing_tr = HashSet::new();
    let mut domains: Vec<(String, u16, String)> = Vec::new();
    let mut seen_domains = HashSet::new();

    for part in query.split('&') {
        if let Some(val) = part
            .strip_prefix("tr=")
            .or_else(|| part.strip_prefix("TR="))
        {
            let decoded = percent_decode_str(val);
            existing_tr.insert(decoded.to_ascii_lowercase());
            if let Some((host, port, path)) = parse_udp_tracker_domain(&decoded) {
                if seen_domains.insert((host.clone(), port)) && domains.len() < 12 {
                    domains.push((host, port, path));
                }
            }
        }
    }

    if domains.is_empty() {
        return trimmed.to_string();
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(1500))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let futs = domains.into_iter().map(|(host, port, path)| {
        let c = &client;
        async move {
            query_doh_ips(c, &host)
                .await
                .into_iter()
                .map(|ip| format_udp_tracker_url(SocketAddr::new(ip, port), &path))
                .collect::<Vec<_>>()
        }
    });

    let mut out = trimmed.to_string();
    for group in join_all(futs).await {
        for direct_url in group {
            if existing_tr.insert(direct_url.to_ascii_lowercase()) {
                out.push_str("&tr=");
                out.push_str(&percent_encode_tracker_url(&direct_url));
            }
        }
    }
    out
}

/// Decodes a 40-char hex string into 20 raw info_hash bytes.
pub fn decode_info_hash_hex(hex_str: &str) -> Option<[u8; 20]> {
    let trimmed = hex_str.trim();
    if trimmed.len() != 40 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 20];
    let bytes = trimmed.as_bytes();
    for i in 0..20 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_own_local_ip(ip: IpAddr, nic: &NicBindInfo) -> bool {
    match ip {
        IpAddr::V4(v4) => nic.ipv4.is_some_and(|local| local == v4),
        IpAddr::V6(v6) => nic
            .ipv6
            .is_some_and(|local| local.segments()[..4] == v6.segments()[..4]),
    }
}

/// Classifies whether an IPv6 address belongs to a major Chinese residential/backbone ISP.
/// Returns `(is_cn_ipv6, is_china_mobile_ipv6)`.
pub fn classify_cn_ipv6(ip: Ipv6Addr) -> (bool, bool) {
    let s = ip.segments();
    // China Mobile (CMNET): 2409:8000::/20 (s[0] == 0x2409 && (s[1] & 0xF000) == 0x8000)
    if s[0] == 0x2409 && (s[1] & 0xF000) == 0x8000 {
        return (true, true);
    }
    // China Unicom: 2408:8000::/20
    if s[0] == 0x2408 && (s[1] & 0xF000) == 0x8000 {
        return (true, false);
    }
    // China Telecom: 240e::/20 (s[0] == 0x240e && (s[1] & 0xF000) == 0x0000 .. 0x0fff -> actually /20 is 240e:0000..240e:0fff, and Telecom also holds broader 240e::/18 up to 240e:3fff)
    if s[0] == 0x240e && s[1] < 0x4000 {
        return (true, false);
    }
    // China Broadcasting Network (CBN): 240a:4000::/21
    if s[0] == 0x240a && (s[1] & 0xF800) == 0x4000 {
        return (true, false);
    }
    // CERNET / CSTNET / China Cloud (Alibaba/Tencent CN IPv6 blocks)
    if s[0] == 0x240c || (s[0] == 0x2402 && s[1] == 0x4e00) || (s[0] == 0x2400 && s[1] == 0xda00) {
        return (true, false);
    }
    (false, false)
}

#[derive(Debug, Clone, Default)]
struct NicBindInfo {
    ipv4: Option<Ipv4Addr>,
    ipv6: Option<Ipv6Addr>,
    #[cfg(windows)]
    if_index: Option<u32>,
}

fn resolve_probe_nic(cfg: Option<&LightingConfig>) -> NicBindInfo {
    let adapters = list_network_adapters();
    let target_name = cfg
        .and_then(|c| c.bound_nic.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|name| {
            adapters
                .iter()
                .find(|a| {
                    a.friendly_name == name
                        || a.friendly_name.eq_ignore_ascii_case(name)
                        || a.id.eq_ignore_ascii_case(name)
                })
                .map(|a| a.friendly_name.clone())
        })
        .or_else(|| recommend_physical_nic().map(|a| a.friendly_name));

    let Some(nic_name) = target_name else {
        return NicBindInfo::default();
    };

    #[cfg(windows)]
    let (ipv4, ipv6, if_index) = resolve_windows_nic_ips_and_index(&nic_name);
    #[cfg(not(windows))]
    let (ipv4, ipv6): (Option<Ipv4Addr>, Option<Ipv6Addr>) = (None, None);

    NicBindInfo {
        ipv4,
        ipv6,
        #[cfg(windows)]
        if_index,
    }
}

#[cfg(windows)]
fn resolve_windows_nic_ips_and_index(
    friendly_name: &str,
) -> (Option<Ipv4Addr>, Option<Ipv6Addr>, Option<u32>) {
    use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_PREFIX, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
    };

    unsafe {
        let mut size: u32 = 16 * 1024;
        let mut buf: Vec<u8> = vec![0; size as usize];
        let mut ret = GetAdaptersAddresses(
            AF_UNSPEC.0 as u32,
            GAA_FLAG_INCLUDE_PREFIX,
            None,
            Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
            &mut size,
        );
        if ret == ERROR_BUFFER_OVERFLOW.0 {
            buf.resize(size as usize, 0);
            ret = GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GAA_FLAG_INCLUDE_PREFIX,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut size,
            );
        }
        if ret != 0 {
            return (None, None, None);
        }

        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let a = &*cur;
            let name = a.FriendlyName.to_string().unwrap_or_default();
            if name == friendly_name || name.eq_ignore_ascii_case(friendly_name) {
                let if_index = Some(a.Anonymous1.Anonymous.IfIndex).filter(|&i| i > 0);
                let mut v4_found = None;
                let mut v6_found = None;
                let mut ua = a.FirstUnicastAddress;
                while !ua.is_null() {
                    let addr = (*ua).Address;
                    if !addr.lpSockaddr.is_null() {
                        let family = (*addr.lpSockaddr).sa_family;
                        if family == AF_INET && addr.iSockaddrLength >= 16 && v4_found.is_none() {
                            let sin = &*(addr.lpSockaddr as *const SOCKADDR_IN);
                            let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                            if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                                v4_found = Some(ip);
                            }
                        } else if family == AF_INET6
                            && addr.iSockaddrLength >= 28
                            && v6_found.is_none()
                        {
                            let sin6 = &*(addr.lpSockaddr as *const SOCKADDR_IN6);
                            let ip = Ipv6Addr::from(sin6.sin6_addr.u.Byte);
                            if !ip.is_loopback()
                                && !ip.is_unicast_link_local()
                                && !ip.is_unspecified()
                                && !ip.is_multicast()
                            {
                                v6_found = Some(ip);
                            }
                        }
                    }
                    ua = (*ua).Next;
                }
                return (v4_found, v6_found, if_index);
            }
            cur = a.Next;
        }
    }
    (None, None, None)
}

#[cfg(windows)]
fn apply_windows_unicast_if(sock: &UdpSocket, if_index: u32, is_ipv6: bool) {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::Networking::WinSock::{
        setsockopt, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, IP_UNICAST_IF, SOCKET,
    };

    let raw = SOCKET(sock.as_raw_socket() as usize);
    let (level, optname, val_bytes) = if is_ipv6 {
        (IPPROTO_IPV6.0, IPV6_UNICAST_IF, if_index.to_ne_bytes())
    } else {
        // IP_UNICAST_IF expects network byte order (big-endian) on Windows.
        (IPPROTO_IP.0, IP_UNICAST_IF, if_index.to_be_bytes())
    };
    unsafe {
        let _ = setsockopt(raw, level, optname, Some(&val_bytes));
    }
}

async fn bind_probe_udp_socket(is_ipv6: bool, nic: &NicBindInfo) -> Option<UdpSocket> {
    let bind_addr = if is_ipv6 {
        let ip = nic.ipv6.unwrap_or(Ipv6Addr::UNSPECIFIED);
        SocketAddr::from((ip, 0))
    } else {
        let ip = nic.ipv4.unwrap_or(Ipv4Addr::UNSPECIFIED);
        SocketAddr::from((ip, 0))
    };

    let sock = match UdpSocket::bind(bind_addr).await {
        Ok(s) => s,
        Err(_) => {
            // Fallback to unspecified address if adapter IP disappeared
            let fallback = if is_ipv6 {
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
            } else {
                SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
            };
            UdpSocket::bind(fallback).await.ok()?
        }
    };

    #[cfg(windows)]
    if let Some(idx) = nic.if_index {
        apply_windows_unicast_if(&sock, idx, is_ipv6);
    }
    Some(sock)
}

fn next_tx_id(seed: u32) -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0x1234_5678);
    nanos ^ seed.wrapping_mul(0x9E37_79B9)
}

async fn bep15_connect(sock: &UdpSocket, tx_id: u32) -> Option<u64> {
    let mut req = [0u8; 16];
    req[0..8].copy_from_slice(&BEP15_PROTOCOL_ID.to_be_bytes());
    req[8..12].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
    req[12..16].copy_from_slice(&tx_id.to_be_bytes());

    sock.send(&req).await.ok()?;
    let mut resp = [0u8; 64];
    let n = timeout(UDP_CONNECT_TIMEOUT, sock.recv(&mut resp))
        .await
        .ok()?
        .ok()?;
    if n < 16 {
        return None;
    }
    let action = u32::from_be_bytes(resp[0..4].try_into().ok()?);
    let rtx = u32::from_be_bytes(resp[4..8].try_into().ok()?);
    if action != ACTION_CONNECT || rtx != tx_id {
        return None;
    }
    Some(u64::from_be_bytes(resp[8..16].try_into().ok()?))
}

#[derive(Debug, Clone, Copy, Default)]
struct ScrapeCounts {
    seeders: u32,
    completed: u32,
    leechers: u32,
}

fn parse_bep15_scrape_response(
    resp: &[u8],
    expected_tx: u32,
    expected_count: usize,
) -> Option<Vec<ScrapeCounts>> {
    if resp.len() < 8 {
        return None;
    }
    let action = u32::from_be_bytes(resp[0..4].try_into().ok()?);
    let rtx = u32::from_be_bytes(resp[4..8].try_into().ok()?);
    if action != ACTION_SCRAPE || rtx != expected_tx {
        return None;
    }
    let avail = (resp.len() - 8) / 12;
    let count = avail.min(expected_count);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = 8 + i * 12;
        let seeders = u32::from_be_bytes(resp[base..base + 4].try_into().ok()?);
        let completed = u32::from_be_bytes(resp[base + 4..base + 8].try_into().ok()?);
        let leechers = u32::from_be_bytes(resp[base + 8..base + 12].try_into().ok()?);
        out.push(ScrapeCounts {
            seeders,
            completed,
            leechers,
        });
    }
    Some(out)
}

fn parse_bep15_announce_peers(
    resp: &[u8],
    expected_tx: u32,
    is_ipv6: bool,
) -> Option<(u32, u32, Vec<IpAddr>)> {
    if resp.len() < 20 {
        return None;
    }
    let action = u32::from_be_bytes(resp[0..4].try_into().ok()?);
    let rtx = u32::from_be_bytes(resp[4..8].try_into().ok()?);
    if action != ACTION_ANNOUNCE || rtx != expected_tx {
        return None;
    }
    let leechers = u32::from_be_bytes(resp[12..16].try_into().ok()?);
    let seeders = u32::from_be_bytes(resp[16..20].try_into().ok()?);
    let peer_bytes = &resp[20..];

    let mut peers = Vec::new();
    if is_ipv6 {
        for chunk in peer_bytes.as_chunks::<18>().0 {
            let octets: [u8; 16] = chunk[0..16].try_into().ok()?;
            let port = u16::from_be_bytes([chunk[16], chunk[17]]);
            if port == 0 {
                continue;
            }
            let ip = Ipv6Addr::from(octets);
            if !ip.is_unspecified() && !ip.is_loopback() && !ip.is_unicast_link_local() {
                peers.push(IpAddr::V6(ip));
            }
        }
    } else {
        for chunk in peer_bytes.as_chunks::<6>().0 {
            let ip = Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]);
            let port = u16::from_be_bytes([chunk[4], chunk[5]]);
            if port == 0 || ip.is_unspecified() || ip.is_loopback() {
                continue;
            }
            peers.push(IpAddr::V4(ip));
        }
    }
    Some((seeders, leechers, peers))
}

#[derive(Debug, Default)]
struct SingleTrackerProbeOutcome {
    responded: bool,
    scrapes: HashMap<String, ScrapeCounts>,
    announces: HashMap<String, (u32, u32, Vec<IpAddr>)>,
}

async fn probe_single_tracker(
    tracker_addr: SocketAddr,
    nic: &NicBindInfo,
    scrape_hashes: &[(String, [u8; 20])],
    announce_hashes: &[(String, [u8; 20])],
    seed: u32,
) -> SingleTrackerProbeOutcome {
    let mut outcome = SingleTrackerProbeOutcome::default();
    let is_ipv6 = tracker_addr.is_ipv6();
    // Skip IPv6 tracker if local NIC has no global IPv6 address (avoids instant ENETUNREACH noise)
    if is_ipv6 && nic.ipv6.is_none() {
        return outcome;
    }

    let Some(sock) = bind_probe_udp_socket(is_ipv6, nic).await else {
        return outcome;
    };
    if sock.connect(tracker_addr).await.is_err() {
        return outcome;
    }

    let Some(conn_id) = bep15_connect(&sock, next_tx_id(seed)).await else {
        return outcome;
    };
    outcome.responded = true;

    // 1. Burst-send all BEP 15 Batch Scrape (`action=2`) chunks and Passive Announce (`action=1`)
    //    requests concurrently on the same socket, keyed by unique transaction IDs.
    let scrape_chunks: Vec<&[(String, [u8; 20])]> =
        scrape_hashes.chunks(MAX_SCRAPE_BATCH).collect();
    let mut pending_scrapes: HashMap<u32, usize> = HashMap::with_capacity(scrape_chunks.len());
    for (chunk_idx, chunk) in scrape_chunks.iter().enumerate() {
        let tx = next_tx_id(seed.wrapping_add(100 + chunk_idx as u32));
        let mut req = Vec::with_capacity(16 + chunk.len() * 20);
        req.extend_from_slice(&conn_id.to_be_bytes());
        req.extend_from_slice(&ACTION_SCRAPE.to_be_bytes());
        req.extend_from_slice(&tx.to_be_bytes());
        for (_, raw) in *chunk {
            req.extend_from_slice(raw);
        }
        if sock.send(&req).await.is_ok() {
            pending_scrapes.insert(tx, chunk_idx);
        }
    }

    let mut pending_announces: HashMap<u32, String> = HashMap::with_capacity(announce_hashes.len());
    if !announce_hashes.is_empty() {
        let mut peer_id = *b"-LA1200-000000000000";
        let nonce = next_tx_id(seed.wrapping_add(777)).to_be_bytes();
        peer_id[8..12].copy_from_slice(&nonce);

        for (idx, (hex, raw)) in announce_hashes.iter().enumerate() {
            let tx = next_tx_id(seed.wrapping_add(500 + idx as u32));
            let mut req = [0u8; 98];
            req[0..8].copy_from_slice(&conn_id.to_be_bytes());
            req[8..12].copy_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
            req[12..16].copy_from_slice(&tx.to_be_bytes());
            req[16..36].copy_from_slice(raw);
            req[36..56].copy_from_slice(&peer_id);
            req[56..64].copy_from_slice(&0u64.to_be_bytes()); // downloaded
            req[64..72].copy_from_slice(&1000u64.to_be_bytes()); // left > 0 so tracker sends seeders
            req[72..80].copy_from_slice(&0u64.to_be_bytes()); // uploaded
            req[80..84].copy_from_slice(&0u32.to_be_bytes()); // event = none
            req[84..88].copy_from_slice(&0u32.to_be_bytes()); // ip = default
            req[88..92].copy_from_slice(&seed.to_be_bytes()); // key
            req[92..96].copy_from_slice(&80i32.to_be_bytes()); // num_want
            req[96..98].copy_from_slice(&6881u16.to_be_bytes()); // port

            if sock.send(&req).await.is_ok() {
                pending_announces.insert(tx, hex.clone());
            }
        }
    }

    // 2. Collect all incoming UDP replies in parallel until everything arrives or the hard deadline hits.
    let deadline = Instant::now() + UDP_RECV_DEADLINE;
    let mut resp = vec![0u8; 4096];
    while !pending_scrapes.is_empty() || !pending_announces.is_empty() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        let Ok(Ok(n)) = timeout(remaining, sock.recv(&mut resp)).await else {
            break;
        };
        if n < 8 {
            continue;
        }
        let Ok(action_bytes) = <[u8; 4]>::try_from(&resp[0..4]) else {
            continue;
        };
        let Ok(tx_bytes) = <[u8; 4]>::try_from(&resp[4..8]) else {
            continue;
        };
        let action = u32::from_be_bytes(action_bytes);
        let rtx = u32::from_be_bytes(tx_bytes);

        if action == ACTION_SCRAPE {
            if let Some(chunk_idx) = pending_scrapes.remove(&rtx) {
                let chunk = scrape_chunks[chunk_idx];
                if let Some(counts) = parse_bep15_scrape_response(&resp[..n], rtx, chunk.len()) {
                    for ((hex, _), cnt) in chunk.iter().zip(counts) {
                        outcome.scrapes.insert(hex.clone(), cnt);
                    }
                }
            }
        } else if action == ACTION_ANNOUNCE {
            if let Some(hex) = pending_announces.remove(&rtx) {
                if let Some(parsed) = parse_bep15_announce_peers(&resp[..n], rtx, is_ipv6) {
                    outcome.announces.insert(hex, parsed);
                }
            }
        }
    }

    outcome
}

fn classify_speed_verdict(
    live_seeders: u32,
    trackers_responded: u32,
    peer_probed: bool,
    ipv6_peers: u32,
    cn_ipv6_peers: u32,
    cmcc_ipv6_peers: u32,
) -> (String, String) {
    if cmcc_ipv6_peers >= 1 {
        return (
            "blazing".to_string(),
            format!("含 {cmcc_ipv6_peers} 移动IPv6 · 预计极速"),
        );
    }
    if cn_ipv6_peers >= 2 {
        return (
            "blazing".to_string(),
            format!("含 {cn_ipv6_peers} 国内IPv6 · 预计极速"),
        );
    }
    if cn_ipv6_peers == 1 {
        return (
            "fast".to_string(),
            format!("含 1 国内IPv6 · 实时 {live_seeders} 活种"),
        );
    }
    if live_seeders >= 150 {
        let label = if peer_probed && ipv6_peers > 0 {
            format!("实时 {live_seeders} 活种 ({ipv6_peers} IPv6) · 极速")
        } else {
            format!("实时 {live_seeders} 活种 · 极速")
        };
        return ("blazing".to_string(), label);
    }
    if live_seeders >= 45 {
        let label = if peer_probed && cn_ipv6_peers == 0 {
            format!("海外 {live_seeders} 活种 · 较快")
        } else {
            format!("实时 {live_seeders} 活种 · 高速")
        };
        return ("fast".to_string(), label);
    }
    if live_seeders >= 12 {
        let label = if peer_probed && cn_ipv6_peers == 0 {
            format!("纯海外 {live_seeders} 活种 · 晚高峰偏慢")
        } else {
            format!("实时 {live_seeders} 活种 · 一般")
        };
        return ("moderate".to_string(), label);
    }
    if live_seeders >= 1 {
        return (
            "slow".to_string(),
            format!("实时仅 {live_seeders} 活种 · 偏慢"),
        );
    }
    if trackers_responded >= 1 {
        return ("dead".to_string(), "实时 0 活种 · 慎下".to_string());
    }
    ("unknown".to_string(), "暂未探测到回包".to_string())
}

/// Runs parallel BEP 15 batch scrape for `hashes` and passive announce CN IPv6 peer probing
/// for `peer_probe_hashes` (capped to 8 hashes to keep latency ~1–2s).
pub async fn probe_releases_health(
    cfg: Option<&LightingConfig>,
    hashes: &[String],
    peer_probe_hashes: &[String],
) -> SearchProbeResponse {
    let started = Instant::now();

    let mut unique_scrape: Vec<(String, [u8; 20])> = Vec::new();
    let mut seen_scrape = HashSet::new();
    for h in hashes.iter().take(70) {
        let lower = h.trim().to_ascii_lowercase();
        if let Some(raw) = decode_info_hash_hex(&lower) {
            if seen_scrape.insert(lower.clone()) {
                unique_scrape.push((lower, raw));
            }
        }
    }

    let mut unique_announce: Vec<(String, [u8; 20])> = Vec::new();
    let mut seen_announce = HashSet::new();
    for h in peer_probe_hashes.iter().take(MAX_PEER_PROBE_HASHES) {
        let lower = h.trim().to_ascii_lowercase();
        if let Some(raw) = decode_info_hash_hex(&lower) {
            if seen_announce.insert(lower.clone()) {
                unique_announce.push((lower.clone(), raw));
                if seen_scrape.insert(lower.clone()) {
                    unique_scrape.push((lower, raw));
                }
            }
        }
    }

    if unique_scrape.is_empty() {
        return SearchProbeResponse::default();
    }

    let tracker_addrs = resolve_probe_trackers().await;
    let nic = resolve_probe_nic(cfg);
    let trackers_queried = tracker_addrs.len();

    let futs = tracker_addrs.iter().enumerate().map(|(i, &addr)| {
        let scrape_ref = &unique_scrape;
        let announce_ref = &unique_announce;
        let nic_ref = &nic;
        async move {
            timeout(
                SINGLE_TRACKER_HARD_TIMEOUT,
                probe_single_tracker(
                    addr,
                    nic_ref,
                    scrape_ref,
                    announce_ref,
                    (i as u32).wrapping_add(1),
                ),
            )
            .await
            .unwrap_or_default()
        }
    });
    let outcomes = join_all(futs).await;
    let trackers_responded = outcomes.iter().filter(|o| o.responded).count();

    let announce_set: HashSet<&str> = unique_announce.iter().map(|(h, _)| h.as_str()).collect();
    let mut results = HashMap::with_capacity(unique_scrape.len());

    for (hex, _) in &unique_scrape {
        let mut max_seeders = 0u32;
        let mut max_leechers = 0u32;
        let mut max_completed = 0u32;
        let mut per_hash_responded = 0u32;
        let mut peer_ips: HashSet<IpAddr> = HashSet::new();
        let mut got_announce = false;

        for out in &outcomes {
            if let Some(sc) = out.scrapes.get(hex) {
                per_hash_responded += 1;
                max_seeders = max_seeders.max(sc.seeders);
                max_leechers = max_leechers.max(sc.leechers);
                max_completed = max_completed.max(sc.completed);
            }
            if let Some((s, l, ips)) = out.announces.get(hex) {
                got_announce = true;
                max_seeders = max_seeders.max(*s);
                max_leechers = max_leechers.max(*l);
                for ip in ips {
                    peer_ips.insert(*ip);
                }
            }
        }

        let peer_probed = announce_set.contains(hex.as_str()) && got_announce;
        let mut ipv4_peers = 0u32;
        let mut ipv6_peers = 0u32;
        let mut cn_ipv6_peers = 0u32;
        let mut cmcc_ipv6_peers = 0u32;

        for ip in &peer_ips {
            if is_own_local_ip(*ip, &nic) {
                continue;
            }
            match ip {
                IpAddr::V4(_) => ipv4_peers += 1,
                IpAddr::V6(v6) => {
                    ipv6_peers += 1;
                    let (is_cn, is_cmcc) = classify_cn_ipv6(*v6);
                    if is_cn {
                        cn_ipv6_peers += 1;
                    }
                    if is_cmcc {
                        cmcc_ipv6_peers += 1;
                    }
                }
            }
        }
        let sampled_peers = ipv4_peers + ipv6_peers;

        let (speed_tier, speed_label) = classify_speed_verdict(
            max_seeders,
            per_hash_responded.max(u32::from(got_announce)),
            peer_probed,
            ipv6_peers,
            cn_ipv6_peers,
            cmcc_ipv6_peers,
        );

        results.insert(
            hex.clone(),
            ReleaseProbeResult {
                info_hash: hex.clone(),
                live_seeders: max_seeders,
                live_leechers: max_leechers,
                live_completed: max_completed,
                trackers_responded: per_hash_responded,
                peer_probed,
                sampled_peers,
                ipv4_peers,
                ipv6_peers,
                cn_ipv6_peers,
                cmcc_ipv6_peers,
                speed_tier,
                speed_label,
            },
        );
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    debug!(
        hashes = unique_scrape.len(),
        peer_probed = unique_announce.len(),
        trackers_queried,
        trackers_responded,
        elapsed_ms,
        "BEP 15 pre-download swarm probe completed"
    );

    SearchProbeResponse {
        elapsed_ms,
        trackers_queried,
        trackers_responded,
        results,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_valid_hex_info_hash() {
        let raw = decode_info_hash_hex("e849aa59cfafb308470593708e2a464d91d0389e").unwrap();
        assert_eq!(raw[0], 0xe8);
        assert_eq!(raw[19], 0x9e);
        assert!(decode_info_hash_hex("short").is_none());
        assert!(decode_info_hash_hex("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_none());
    }

    #[test]
    fn classifies_china_isp_ipv6_prefixes_accurately() {
        // China Mobile (user's exact prefix)
        assert_eq!(
            classify_cn_ipv6("2409:8a55:a16:e534:79a0:8d8d:9f6a:f74e".parse().unwrap()),
            (true, true)
        );
        // China Unicom
        assert_eq!(
            classify_cn_ipv6("2408:8207:1912:abcd::1".parse().unwrap()),
            (true, false)
        );
        // China Telecom
        assert_eq!(
            classify_cn_ipv6("240e:390:48a0::1234".parse().unwrap()),
            (true, false)
        );
        // Europe & US IPv6 must NOT match CN
        assert_eq!(
            classify_cn_ipv6("2a01:5a8:306:ff0b:34c2:279c:558b:4606".parse().unwrap()),
            (false, false)
        );
        assert_eq!(
            classify_cn_ipv6("2606:6080:1001:43:3b1e:70c1:97de:501a".parse().unwrap()),
            (false, false)
        );
    }

    #[test]
    fn parses_bep15_scrape_and_compact_peers() {
        let mut scrape_pkt = Vec::new();
        scrape_pkt.extend_from_slice(&ACTION_SCRAPE.to_be_bytes());
        scrape_pkt.extend_from_slice(&42u32.to_be_bytes());
        scrape_pkt.extend_from_slice(&128u32.to_be_bytes()); // seeders
        scrape_pkt.extend_from_slice(&999u32.to_be_bytes()); // completed
        scrape_pkt.extend_from_slice(&17u32.to_be_bytes()); // leechers
        let parsed = parse_bep15_scrape_response(&scrape_pkt, 42, 1).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].seeders, 128);
        assert_eq!(parsed[0].completed, 999);
        assert_eq!(parsed[0].leechers, 17);

        // Compact IPv6 announce packet
        let mut ann = Vec::new();
        ann.extend_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
        ann.extend_from_slice(&77u32.to_be_bytes());
        ann.extend_from_slice(&1800u32.to_be_bytes()); // interval
        ann.extend_from_slice(&5u32.to_be_bytes()); // leechers
        ann.extend_from_slice(&40u32.to_be_bytes()); // seeders
        let cn_ip: Ipv6Addr = "2409:8a55:1::1".parse().unwrap();
        ann.extend_from_slice(&cn_ip.octets());
        ann.extend_from_slice(&51413u16.to_be_bytes());
        let (seeders, leechers, peers) = parse_bep15_announce_peers(&ann, 77, true).unwrap();
        assert_eq!((seeders, leechers), (40, 5));
        assert_eq!(peers, vec![IpAddr::V6(cn_ip)]);
    }

    #[test]
    fn filters_own_ipv6_slash64_self_echo() {
        let nic = NicBindInfo {
            ipv4: Some(Ipv4Addr::new(192, 168, 5, 43)),
            ipv6: Some("2409:8a55:a16:e534:79a0:8d8d:9f6a:f74e".parse().unwrap()),
            #[cfg(windows)]
            if_index: Some(11),
        };
        // Same /64 prefix (e.g., privacy temporary IPv6 on same host) must be excluded
        assert!(is_own_local_ip(
            IpAddr::V6("2409:8a55:a16:e534:7c61:1ef0:b300:e710".parse().unwrap()),
            &nic
        ));
        // Different China Mobile subscriber prefix must NOT be excluded
        assert!(!is_own_local_ip(
            IpAddr::V6("2409:8a1e:7b20:1111::42".parse().unwrap()),
            &nic
        ));
    }

    #[test]
    fn speed_verdict_prioritizes_cmcc_and_cn_ipv6() {
        let (tier, label) = classify_speed_verdict(20, 3, true, 4, 2, 1);
        assert_eq!(tier, "blazing");
        assert!(label.contains("移动IPv6"));

        let (tier2, label2) = classify_speed_verdict(0, 3, false, 0, 0, 0);
        assert_eq!(tier2, "dead");
        assert!(label2.contains("慎下"));
    }

    #[test]
    fn parses_udp_tracker_domains_and_skips_ip_literals() {
        assert_eq!(
            parse_udp_tracker_domain("udp://tracker.dler.org:6969/announce"),
            Some((
                "tracker.dler.org".to_string(),
                6969,
                "/announce".to_string()
            ))
        );
        assert_eq!(
            parse_udp_tracker_domain(&percent_decode_str(
                "udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce"
            )),
            Some((
                "tracker.opentrackr.org".to_string(),
                1337,
                "/announce".to_string()
            ))
        );
        // IPv4 and IPv6 literals must be skipped (already direct IP)
        assert!(parse_udp_tracker_domain("udp://93.158.213.92:1337/announce").is_none());
        assert!(parse_udp_tracker_domain("udp://[2409:8a55::1]:6969/announce").is_none());
        // HTTP trackers are skipped
        assert!(parse_udp_tracker_domain("https://torrent.ubuntu.com/announce").is_none());
    }

    #[test]
    fn rejects_clash_mihomo_fake_ip_range() {
        assert!(is_fake_ip_v4(Ipv4Addr::new(198, 18, 0, 1)));
        assert!(is_fake_ip_v4(Ipv4Addr::new(198, 18, 109, 126)));
        assert!(is_fake_ip_v4(Ipv4Addr::new(198, 19, 255, 254)));
        assert!(!is_fake_ip_v4(Ipv4Addr::new(93, 158, 213, 92)));
        assert!(!is_fake_ip_v4(Ipv4Addr::new(211, 75, 205, 188)));
    }

    #[tokio::test]
    async fn concurrent_mock_udp_tracker_probes_16_hashes_under_deadline() {
        let mock_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = mock_sock.local_addr().unwrap();
        let blackhole_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let blackhole_addr = blackhole_sock.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while let Ok(Ok((n, peer))) =
                timeout(Duration::from_secs(3), mock_sock.recv_from(&mut buf)).await
            {
                if n < 16 {
                    continue;
                }
                let action = u32::from_be_bytes(buf[8..12].try_into().unwrap());
                let tx = u32::from_be_bytes(buf[12..16].try_into().unwrap());
                match action {
                    ACTION_CONNECT => {
                        let mut reply = [0u8; 16];
                        reply[0..4].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
                        reply[4..8].copy_from_slice(&tx.to_be_bytes());
                        reply[8..16].copy_from_slice(&0xCAFE_BABEu64.to_be_bytes());
                        let _ = mock_sock.send_to(&reply, peer).await;
                    }
                    ACTION_SCRAPE => {
                        let count = (n - 16) / 20;
                        let mut reply = Vec::with_capacity(8 + count * 12);
                        reply.extend_from_slice(&ACTION_SCRAPE.to_be_bytes());
                        reply.extend_from_slice(&tx.to_be_bytes());
                        for _ in 0..count {
                            reply.extend_from_slice(&250u32.to_be_bytes()); // seeders
                            reply.extend_from_slice(&1200u32.to_be_bytes()); // completed
                            reply.extend_from_slice(&40u32.to_be_bytes()); // leechers
                        }
                        let _ = mock_sock.send_to(&reply, peer).await;
                    }
                    ACTION_ANNOUNCE => {
                        let mut reply = Vec::with_capacity(26);
                        reply.extend_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
                        reply.extend_from_slice(&tx.to_be_bytes());
                        reply.extend_from_slice(&1800u32.to_be_bytes());
                        reply.extend_from_slice(&40u32.to_be_bytes());
                        reply.extend_from_slice(&250u32.to_be_bytes());
                        reply.extend_from_slice(&[93, 158, 213, 92]);
                        reply.extend_from_slice(&51413u16.to_be_bytes());
                        let _ = mock_sock.send_to(&reply, peer).await;
                    }
                    _ => {}
                }
            }
        });

        let hashes: Vec<(String, [u8; 20])> = (0u8..16)
            .map(|i| {
                let raw = [i + 1; 20];
                let hex = format!("{:02x}", i + 1).repeat(20);
                (hex, raw)
            })
            .collect();
        let nic = NicBindInfo::default();

        let started = Instant::now();
        let (good_out, dead_out) = tokio::join!(
            timeout(
                SINGLE_TRACKER_HARD_TIMEOUT,
                probe_single_tracker(mock_addr, &nic, &hashes, &hashes, 1),
            ),
            timeout(
                SINGLE_TRACKER_HARD_TIMEOUT,
                probe_single_tracker(blackhole_addr, &nic, &hashes, &hashes, 2),
            ),
        );
        let elapsed = started.elapsed();
        server_task.abort();
        drop(blackhole_sock);

        assert!(
            elapsed < Duration::from_millis(1900),
            "burst-concurrent probe with blackhole tracker took too long: {elapsed:?}"
        );
        let good = good_out.expect("mock tracker should not time out");
        assert!(good.responded);
        assert_eq!(good.scrapes.len(), 16);
        assert_eq!(good.announces.len(), 16);

        let dead = dead_out.unwrap_or_default();
        assert!(!dead.responded);
    }
}
