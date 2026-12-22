use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{OnceLock, RwLock as StdRwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::api_keys::read_servarr_api_key;
#[cfg(test)]
use crate::download_engine::qbittorrent::build_torrent_multipart_body;
pub use crate::download_engine::qbittorrent::{
    fetch_qb_snapshot, qb_add_torrent_bytes, qb_add_url, qb_delete, qb_set_paused,
};
use crate::download_engine::{AddSource, DownloadBackendManager};
use crate::state::LightingConfig;
use crate::tracker_probe::{probe_releases_health, ReleaseProbeResult};

const SEARCH_API_TIMEOUT: Duration = Duration::from_secs(22);
const PROXY_RESOLVE_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_TORRENT_BYTES: usize = 16 * 1024 * 1024;
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(300);
const SEARCH_CACHE_MAX_ENTRIES: usize = 48;

#[derive(Debug, Clone)]
struct CachedSearchEntry {
    fetched_at: Instant,
    releases: Vec<SearchRelease>,
}

static SEARCH_CACHE: OnceLock<StdRwLock<HashMap<(String, u8), CachedSearchEntry>>> =
    OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTask {
    pub hash: String,
    pub name: String,
    pub category: String,
    pub size_bytes: u64,
    pub progress: f32,
    pub dlspeed_bps: u64,
    pub upspeed_bps: u64,
    pub eta_secs: i64,
    pub state: String,
    pub paused: bool,
    pub seeds: u32,
    pub seeding_time_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerBreakdown {
    pub live: u32,
    pub connecting: u32,
    pub queued: u32,
    pub seen: u32,
    pub live_tcp: u32,
    pub live_utp: u32,
    pub live_seeders: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckItem {
    pub id: String,
    pub level: String,
    pub title: String,
    pub detail: String,
    pub action_label: Option<String>,
    pub action_kind: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineHealthSummary {
    pub level: String,
    pub headline: String,
    pub checks: Vec<HealthCheckItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentPeerItem {
    pub addr: String,
    pub client: String,
    pub conn_kind: String,
    pub state: String,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub errors: u32,
    pub incoming: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFileItem {
    pub id: usize,
    pub path: String,
    pub size_bytes: u64,
    pub progress_bytes: u64,
    pub included: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentDetailSnapshot {
    pub hash: String,
    pub name: String,
    pub state: String,
    pub total_bytes: u64,
    pub progress_bytes: u64,
    pub peer_breakdown: PeerBreakdown,
    pub peers: Vec<TorrentPeerItem>,
    pub trackers: Vec<String>,
    pub files: Vec<TorrentFileItem>,
    pub pieces_total: u32,
    pub pieces_have: u32,
    pub piece_buckets: Vec<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadDeckSnapshot {
    pub online: bool,
    pub down_bps: u64,
    pub up_bps: u64,
    pub tasks: Vec<DownloadTask>,
    #[serde(default)]
    pub peer_breakdown: PeerBreakdown,
    #[serde(default)]
    pub dht_nodes: usize,
    #[serde(default)]
    pub tracker_count: usize,
    #[serde(default)]
    pub active_nic: Option<String>,
    #[serde(default)]
    pub encryption_mode: String,
    #[serde(rename = "uploadLimitKB", default)]
    pub upload_limit_kb: u32,
    #[serde(default)]
    pub disk: crate::disk_space::DiskSpaceSummary,
    #[serde(default)]
    pub health: EngineHealthSummary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchCategory {
    #[default]
    All,
    Tv,
    Movie,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseSpecBadges {
    pub resolution: Option<String>,
    pub remux: bool,
    pub dolby_vision: bool,
    pub hdr: bool,
    pub truehd: bool,
    pub atmos: bool,
    pub ddp: bool,
    pub pure_dts: bool,
    #[serde(default)]
    pub russian_dub_only: bool,
    #[serde(default)]
    pub multi_indexer_count: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRelease {
    pub guid: String,
    pub title: String,
    pub indexer: String,
    pub size_bytes: u64,
    pub seeders: u32,
    pub download_url: Option<String>,
    pub magnet_url: Option<String>,
    pub info_hash: Option<String>,
    pub has_magnet: bool,
    pub has_torrent: bool,
    pub link_type: String,
    pub category_label: String,
    pub is_tv: bool,
    pub lg_c5_score: i32,
    pub lg_c5_tag: String,
    pub lg_c5_good: bool,
    pub badges: ReleaseSpecBadges,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ReleaseProbeResult>,
}

fn is_magnet_uri(s: &str) -> bool {
    let prefix = s.trim().get(..7);
    prefix.is_some_and(|p| p.eq_ignore_ascii_case("magnet:"))
}

fn is_base32_byte(b: u8) -> bool {
    matches!(b.to_ascii_uppercase(), b'A'..=b'Z' | b'2'..=b'7')
}

fn decode_base32_btih_to_hex(b32: &str) -> Option<String> {
    if b32.len() != 32 {
        return None;
    }
    let mut out = [0u8; 20];
    let mut bit_buf: u32 = 0;
    let mut bits_left: u8 = 0;
    let mut idx = 0usize;
    for ch in b32.bytes() {
        let val = match ch.to_ascii_uppercase() {
            b'A'..=b'Z' => ch.to_ascii_uppercase() - b'A',
            b'2'..=b'7' => (ch - b'2') + 26,
            _ => return None,
        };
        bit_buf = (bit_buf << 5) | u32::from(val);
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            if idx >= 20 {
                return None;
            }
            out[idx] = ((bit_buf >> bits_left) & 0xFF) as u8;
            idx += 1;
        }
    }
    if idx != 20 {
        return None;
    }
    let mut hex = String::with_capacity(40);
    for b in out {
        let _ = write!(hex, "{b:02x}");
    }
    Some(hex)
}

fn normalize_info_hash(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    let len = trimmed.len();
    let is_hex = (len == 40 || len == 64) && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    let is_base32 = len == 32 && trimmed.bytes().all(is_base32_byte);
    if is_hex {
        Some(trimmed.to_ascii_lowercase())
    } else if is_base32 {
        decode_base32_btih_to_hex(trimmed).or_else(|| Some(trimmed.to_ascii_uppercase()))
    } else {
        None
    }
}

fn extract_btih_from_magnet(magnet: &str) -> Option<String> {
    let lower = magnet.to_ascii_lowercase();
    let needle = "urn:btih:";
    let pos = lower.find(needle)?;
    let rest = &magnet[pos + needle.len()..];
    let token = rest.split(['&', '#', ' ']).next().unwrap_or("");
    normalize_info_hash(Some(token))
}

fn percent_encode_query_value(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn build_magnet_from_hash(info_hash: &str, title: &str) -> String {
    let xt = if info_hash.len() == 64 {
        format!("urn:btmh:1220{info_hash}")
    } else {
        format!("urn:btih:{info_hash}")
    };
    let clean_title = title.trim();
    if clean_title.is_empty() {
        format!("magnet:?xt={xt}")
    } else {
        let encoded = percent_encode_query_value(clean_title);
        format!("magnet:?xt={xt}&dn={encoded}")
    }
}

fn resolve_release_links(
    guid: &str,
    title: &str,
    raw_download: Option<&str>,
    raw_magnet: Option<&str>,
    raw_info_hash: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    let info_hash = normalize_info_hash(raw_info_hash);
    let clean_download = raw_download.map(str::trim).filter(|s| !s.is_empty());
    let clean_magnet = raw_magnet.map(str::trim).filter(|s| !s.is_empty());

    let magnet_url = if let Some(m) = clean_magnet.filter(|s| is_magnet_uri(s)) {
        Some(m.to_string())
    } else if let Some(d) = clean_download.filter(|s| is_magnet_uri(s)) {
        Some(d.to_string())
    } else if is_magnet_uri(guid) {
        Some(guid.trim().to_string())
    } else {
        let synthesized = info_hash.as_deref();
        synthesized.map(|h| build_magnet_from_hash(h, title))
    };

    let http_download = clean_download.filter(|s| !is_magnet_uri(s));
    let download_url = http_download.map(str::to_string);
    let final_hash = info_hash.or_else(|| magnet_url.as_deref().and_then(extract_btih_from_magnet));

    (download_url, magnet_url, final_hash)
}

fn is_loopback_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]")
}

fn is_valid_torrent_payload(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes.len() <= MAX_TORRENT_BYTES
        && bytes.starts_with(b"d")
        && bytes.windows(6).any(|w| w == b"4:info")
}

async fn resolve_download_url(url: &str) -> Option<AddSource> {
    let mut current = url.trim().to_string();
    for _ in 0..5 {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(PROXY_RESOLVE_TIMEOUT);
        if is_loopback_http_url(&current) {
            builder = builder.no_proxy();
        }
        let client = builder.build().ok()?;
        let resp = client.get(&current).send().await.ok()?;
        let status = resp.status();

        if status.is_redirection() {
            let loc_val = resp.headers().get(reqwest::header::LOCATION)?;
            let loc = loc_val.to_str().ok()?.trim();
            if is_magnet_uri(loc) {
                return Some(AddSource::Magnet(loc.to_string()));
            }
            let base = reqwest::Url::parse(&current).ok()?;
            let next = base.join(loc).ok()?;
            if is_magnet_uri(next.as_str()) {
                return Some(AddSource::Magnet(next.to_string()));
            }
            if next.scheme() != "http" && next.scheme() != "https" {
                return None;
            }
            current = next.to_string();
            continue;
        }

        if status.is_success() {
            let bytes = resp.bytes().await.ok()?;
            if is_valid_torrent_payload(&bytes) {
                return Some(AddSource::TorrentBytes(bytes.to_vec()));
            }
        }
        break;
    }
    None
}

/// Resolves a Prowlarr release link into a normalized `AddSource` (`Magnet` / `TorrentBytes` / `HttpUrl`).
pub async fn resolve_grab_source(url: &str) -> Result<AddSource, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("该资源缺少磁力链接或种子下载地址".to_string());
    }
    if is_magnet_uri(trimmed) {
        return Ok(AddSource::Magnet(trimmed.to_string()));
    }
    Ok(resolve_download_url(trimmed)
        .await
        .unwrap_or_else(|| AddSource::HttpUrl(trimmed.to_string())))
}

// ---------------------------------------------------------------------------
// Prowlarr Unified Search + LG OLED C5 Blu-ray Scoring
// ---------------------------------------------------------------------------

fn tokenize_release(title: &str) -> Vec<String> {
    title
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '+')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

pub fn parse_release_badges(title: &str) -> ReleaseSpecBadges {
    let lower = title.to_ascii_lowercase();
    let tokens = tokenize_release(title);
    let has_tok = |needle: &str| tokens.iter().any(|t| t == needle);

    let resolution = if has_tok("2160p") || has_tok("4k") || has_tok("uhd") {
        Some("4K".to_string())
    } else if has_tok("1080p") {
        Some("1080P".to_string())
    } else if has_tok("720p") {
        Some("720P".to_string())
    } else {
        None
    };

    let remux = has_tok("remux") || lower.contains("bdremux");
    let truehd = has_tok("truehd") || lower.contains("truehd");
    let atmos = has_tok("atmos");
    let ddp = has_tok("eac3")
        || has_tok("ddp")
        || has_tok("dd+")
        || lower.contains("e-ac-3")
        || lower.contains("ddp5")
        || lower.contains("ddp7")
        || lower.contains("dd+5")
        || lower.contains("dd+7");
    let ac3 = has_tok("ac3")
        || lower.contains("ac-3")
        || has_tok("dd5")
        || lower.contains("dd 5 1")
        || lower.contains("dd.5.1")
        || lower.contains("dd5.1");
    let dolby_vision = has_tok("dv")
        || has_tok("dovi")
        || lower.contains("dolby vision")
        || lower.contains("dolby.vision")
        || lower.contains("dolby-vision")
        || lower.contains("dolby_vision");
    let hdr =
        has_tok("hdr") || has_tok("hdr10") || has_tok("hdr10+") || lower.contains("hdr10plus");
    let has_dts = has_tok("dts")
        || has_tok("dtshd")
        || has_tok("dtsx")
        || lower.contains("dts-hd")
        || lower.contains("dts.hd")
        || lower.contains("dts:x")
        || lower.contains("dts-x");
    let pure_dts = has_dts && !(truehd || ddp || ac3 || atmos);

    ReleaseSpecBadges {
        resolution,
        remux,
        dolby_vision,
        hdr,
        truehd,
        atmos,
        ddp,
        pure_dts,
        russian_dub_only: false,
        multi_indexer_count: 1,
    }
}

fn contains_cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

fn is_russian_indexer(indexer: &str) -> bool {
    let l = indexer.to_ascii_lowercase();
    l.contains("rutor")
        || l.contains("noname")
        || l.contains("nnm")
        || l.contains("rutracker")
        || l.contains("bigfan")
        || l.contains("megapeer")
}

/// Detects Russian-only dubbed releases (e.g. RuTor/NNM-Club WEB-DL with `Dub`/`MVO` and no
/// `Original`/`ENG`/Remux/Blu-Ray indicator) so English-track & BDRemux releases always outrank them.
pub(crate) fn is_russian_dub_only_release(
    title: &str,
    indexer: &str,
    badges: &ReleaseSpecBadges,
) -> bool {
    let from_ru = is_russian_indexer(indexer) || contains_cyrillic(title);
    if !from_ru {
        return false;
    }
    let lower = title.to_ascii_lowercase();
    let tokens = tokenize_release(title);
    let has_tok = |needle: &str| tokens.iter().any(|t| t == needle);

    let keeps_original_audio = badges.remux
        || lower.contains("bdremux")
        || lower.contains("uhd blu-ray")
        || lower.contains("uhd bluray")
        || lower.contains("blu-ray disc")
        || has_tok("bdmv")
        || has_tok("eng")
        || has_tok("original")
        || has_tok("orig")
        || has_tok("multi")
        || has_tok("dual")
        || lower.contains("оригинал")
        || lower.contains("eng sub");

    !keeps_original_audio
}

fn format_merged_indexers(names: &[String]) -> String {
    match names.len() {
        0 => "Prowlarr".to_string(),
        1 => names[0].clone(),
        2 => format!("{} + {}", names[0], names[1]),
        n => format!("{} + {} +{} 站", names[0], names[1], n - 2),
    }
}

/// Deduplicates releases that share the exact same BitTorrent `info_hash` across multiple indexers,
/// preserving the cleanest title, merging magnet/torrent links, keeping the highest seeder count,
/// and rewarding cross-indexer consensus (`+80` per extra indexer, capped at `+240`).
pub(crate) fn dedupe_releases_by_info_hash(releases: Vec<SearchRelease>) -> Vec<SearchRelease> {
    let mut out: Vec<SearchRelease> = Vec::with_capacity(releases.len());
    let mut hash_to_idx: HashMap<String, (usize, Vec<String>)> = HashMap::new();

    for rel in releases {
        let Some(ref raw_hash) = rel.info_hash else {
            out.push(rel);
            continue;
        };
        let key = raw_hash.trim().to_ascii_lowercase();
        if key.is_empty() {
            out.push(rel);
            continue;
        }

        if let Some((existing_idx, idx_names)) = hash_to_idx.get_mut(&key) {
            let existing = &mut out[*existing_idx];
            let incoming_indexer = rel.indexer.trim().to_string();
            if !incoming_indexer.is_empty()
                && !idx_names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&incoming_indexer))
            {
                idx_names.push(incoming_indexer);
            }

            // Prefer a clean non-Cyrillic English title when both English and Russian indexers carry the same hash
            if contains_cyrillic(&existing.title) && !contains_cyrillic(&rel.title) {
                existing.title = rel.title.clone();
                if existing.badges.russian_dub_only && !rel.badges.russian_dub_only {
                    existing.badges.russian_dub_only = false;
                    existing.lg_c5_score += 650;
                }
            }

            if existing.magnet_url.is_none() && rel.magnet_url.is_some() {
                existing.magnet_url = rel.magnet_url;
                existing.has_magnet = true;
                existing.link_type = "magnet".to_string();
            }
            if existing.download_url.is_none() && rel.download_url.is_some() {
                existing.download_url = rel.download_url;
                existing.has_torrent = true;
            }
            if rel.size_bytes > existing.size_bytes {
                existing.size_bytes = rel.size_bytes;
            }
            if rel.seeders > existing.seeders {
                let old_bonus = seeder_health_bonus(existing.seeders);
                let new_bonus = seeder_health_bonus(rel.seeders);
                existing.seeders = rel.seeders;
                existing.lg_c5_score += new_bonus - old_bonus;
            }
            if rel.lg_c5_good && !existing.lg_c5_good {
                existing.lg_c5_good = true;
            }
            existing.indexer = format_merged_indexers(idx_names);
            let prev_count = existing.badges.multi_indexer_count.max(1);
            let new_count = (idx_names.len() as u8).max(1);
            if new_count > prev_count {
                let prev_multi_bonus = i32::from(prev_count.saturating_sub(1)).min(3) * 80;
                let new_multi_bonus = i32::from(new_count.saturating_sub(1)).min(3) * 80;
                existing.badges.multi_indexer_count = new_count;
                existing.lg_c5_score += new_multi_bonus - prev_multi_bonus;
            }
        } else {
            let idx = out.len();
            let first_name = if rel.indexer.trim().is_empty() {
                "Prowlarr".to_string()
            } else {
                rel.indexer.trim().to_string()
            };
            hash_to_idx.insert(key, (idx, vec![first_name]));
            out.push(rel);
        }
    }

    out
}

/// Detects single-episode TV tokens such as `S01E04`, `S1E2`, `S02E10E11`.
pub(crate) fn is_single_episode_release(title: &str) -> bool {
    let bytes = title.as_bytes();
    for i in 0..bytes.len() {
        if !bytes[i].eq_ignore_ascii_case(&b's') {
            continue;
        }
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            continue;
        }
        let mut j = i + 1;
        let s_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() && j - s_start < 2 {
            j += 1;
        }
        if j == s_start || j >= bytes.len() || !bytes[j].eq_ignore_ascii_case(&b'e') {
            continue;
        }
        j += 1;
        if j < bytes.len() && bytes[j].is_ascii_digit() {
            return true;
        }
    }
    false
}

/// Detects full-season / complete TV packs such as `S01`, `Season 1`, `Complete` (not a single episode).
pub(crate) fn is_season_pack_release(title: &str) -> bool {
    if is_single_episode_release(title) {
        return false;
    }
    let lower = title.to_ascii_lowercase();
    if lower.contains("season ")
        || lower.contains("complete")
        || lower.contains("全季")
        || lower.contains("合集")
    {
        return true;
    }
    let tokens = tokenize_release(title);
    tokens.iter().any(|t| {
        let b = t.as_bytes();
        (b.len() == 2 || b.len() == 3) && b[0] == b's' && b[1..].iter().all(|c| c.is_ascii_digit())
    })
}

fn seeder_health_bonus(seeders: u32) -> i32 {
    if seeders == 0 {
        -300
    } else {
        (((seeders as f64) + 1.0).log2() * 75.0).min(750.0) as i32
    }
}

/// Scores a torrent release title against LG OLED C5 + Jellyfin Direct Play preferences.
pub fn score_lg_c5_release(title: &str) -> (i32, String, bool) {
    let lower = title.to_ascii_lowercase();
    let tokens = tokenize_release(title);
    let has_tok = |needle: &str| tokens.iter().any(|t| t == needle);
    let b = parse_release_badges(title);

    let is_web_source = has_tok("web")
        || has_tok("webrip")
        || lower.contains("web-dl")
        || lower.contains("web.dl")
        || lower.contains("webdl")
        || has_tok("atvp")
        || has_tok("nf")
        || has_tok("amzn")
        || has_tok("dsnp")
        || has_tok("hmax");
    let has_lossy_dd = b.ddp
        || has_tok("ac3")
        || lower.contains("ac-3")
        || has_tok("dd5")
        || lower.contains("dd 5 1")
        || lower.contains("dd.5.1")
        || lower.contains("dd5.1");
    let is_truehd_class = b.truehd || (b.atmos && !has_lossy_dd && !is_web_source);
    let is_hevc_10bit = (has_tok("hevc") || has_tok("x265") || has_tok("h265"))
        && (has_tok("10bit") || lower.contains("10-bit") || has_tok("hi10p"));

    let mut score: i32 = 0;
    match b.resolution.as_deref() {
        Some("4K") => score += 1000,
        Some("1080P") => score += 450,
        Some("720P") => score += 100,
        _ => {}
    }
    if b.remux {
        score += 400;
    }
    if is_truehd_class {
        score += 900;
        if b.atmos {
            score += 150;
        }
    } else if has_lossy_dd || b.atmos {
        score += 350;
        if b.atmos {
            score += 180;
        }
    }
    if b.dolby_vision {
        score += 450;
    } else if b.hdr {
        score += 150;
    }
    if is_hevc_10bit {
        score += 120;
    } else if has_tok("hevc") || has_tok("x265") || has_tok("h265") {
        score += 60;
    }

    if b.pure_dts {
        score -= 220;
        return (score, format!("纯 DTS ({score})"), false);
    }

    let tag = if b.dolby_vision && is_truehd_class {
        format!("DV + TrueHD (+{score})")
    } else if is_truehd_class {
        format!("TrueHD Atmos (+{score})")
    } else if b.dolby_vision && (has_lossy_dd || b.atmos) {
        format!("DV + DD+ (+{score})")
    } else if b.atmos && has_lossy_dd {
        format!("DD+ Atmos (+{score})")
    } else if b.ddp {
        format!("DD+ / EAC3 (+{score})")
    } else if b.dolby_vision {
        format!("Dolby Vision (+{score})")
    } else if is_hevc_10bit {
        "HEVC 10bit 直出".to_string()
    } else if has_tok("hevc") || has_tok("x265") || has_tok("h265") {
        "HEVC 兼容直出".to_string()
    } else {
        "标准直出".to_string()
    };

    (score, tag, true)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrCategory {
    #[serde(default)]
    id: i32,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrSearchItem {
    #[serde(default)]
    guid: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    indexer: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    seeders: Option<u32>,
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default)]
    magnet_url: Option<String>,
    #[serde(default)]
    info_hash: Option<String>,
    #[serde(default)]
    categories: Vec<ProwlarrCategory>,
}

fn title_explicitly_looks_tv(title: &str) -> bool {
    if is_single_episode_release(title) || is_season_pack_release(title) {
        return true;
    }
    let lower = title.to_ascii_lowercase();
    lower.contains("lolihouse") || lower.contains("nyaa")
}

fn classify_prowlarr_item(title: &str, categories: &[ProwlarrCategory]) -> (bool, String) {
    let title_is_tv = title_explicitly_looks_tv(title);
    if title_is_tv {
        for c in categories {
            let name_l = c.name.to_ascii_lowercase();
            if c.id == 5070 || name_l.contains("anime") || name_l.contains("动漫") {
                return (true, "番剧 / 剧集".to_string());
            }
        }
        return (true, "剧集 / 整季".to_string());
    }

    let has_movie_cat = categories.iter().any(|c| (2000..3000).contains(&c.id));
    if has_movie_cat {
        return (false, "电影".to_string());
    }

    let has_anime_cat = categories.iter().any(|c| {
        let name_l = c.name.to_ascii_lowercase();
        c.id == 5070 || name_l.contains("anime") || name_l.contains("动漫")
    });
    if has_anime_cat {
        return (true, "番剧 / 剧集".to_string());
    }

    // Public aggregators like Knaben frequently tag UHD Blu-Ray REMUX movies under 5000/TV
    // even when the release title has no S01/E01/Season marker; treat clean cinema titles as movies.
    let lower = title.to_ascii_lowercase();
    let looks_cinema_release = lower.contains("remux")
        || lower.contains("uhd")
        || lower.contains("bluray")
        || lower.contains("blu-ray")
        || lower.contains("bdrip")
        || lower.contains("brrip");
    if looks_cinema_release {
        return (false, "电影".to_string());
    }

    for c in categories {
        if (5000..6000).contains(&c.id) {
            return (true, "剧集 / 整季".to_string());
        }
    }

    (false, "电影".to_string())
}

fn release_sort_key(
    rel: &SearchRelease,
    query_wants_single_ep: bool,
) -> (u8, u8, u8, u8, u32, u8, u8, u8, u32, u8, u64) {
    let probe = rel.probe.as_ref();
    let is_probed_dead = probe.is_some_and(|p| p.speed_tier == "dead");
    let effective_seeders = match probe {
        Some(p) if p.trackers_responded >= 1 => p.live_seeders,
        _ => rel.seeders,
    };

    // 1. Alive vs Dub-Only vs Dead
    let alive_tier = if is_probed_dead || (probe.is_none() && rel.seeders == 0) {
        0u8
    } else if rel.badges.russian_dub_only {
        1u8
    } else {
        2u8
    };

    // 2. Unified Resolution Bucket (4K > 1080P > 720P > Other)
    let resolution_rank = match rel.badges.resolution.as_deref() {
        Some("4K") => 3u8,
        Some("1080P") => 2u8,
        Some("720P") => 1u8,
        _ => 0u8,
    };

    // 3. TV Season Pack vs Single Episode (when user did not search a specific episode)
    let tv_pack_rank = if rel.is_tv && !query_wants_single_ep {
        if is_season_pack_release(&rel.title) {
            2u8
        } else if is_single_episode_release(&rel.title) {
            0u8
        } else {
            1u8
        }
    } else {
        1u8
    };

    // 4. Plan 2 Domestic Speed Tier inside the same resolution bucket:
    //    CMCC IPv6 (4) > Other CN IPv6 (3) > Live Blazing >=150 (2) > Live Fast >=40 or Hot Static >=80 (1) > Other (0)
    let cmcc_ipv6 = probe.map_or(0, |p| p.cmcc_ipv6_peers);
    let cn_ipv6 = probe.map_or(0, |p| p.cn_ipv6_peers);
    let cn_speed_tier = if cmcc_ipv6 >= 1 {
        4u8
    } else if cn_ipv6 >= 1 {
        3u8
    } else if probe.is_some_and(|p| p.live_seeders >= 150) {
        2u8
    } else if probe.is_some_and(|p| p.live_seeders >= 40) || (probe.is_none() && rel.seeders >= 80)
    {
        1u8
    } else {
        0u8
    };
    let cn_peer_count = cmcc_ipv6.saturating_mul(10).saturating_add(cn_ipv6);

    // 5. Quality & Source Tier within the same speed tier (REMUX > UHD BluRay > WEB-DL/BDRip)
    let lower = rel.title.to_ascii_lowercase();
    let is_remux_or_uhd = if rel.badges.remux {
        2u8
    } else if lower.contains("uhd")
        || lower.contains("bluray")
        || lower.contains("blu-ray")
        || rel.size_bytes >= 15 * 1024 * 1024 * 1024
    {
        1u8
    } else {
        0u8
    };

    // 6. HDR / DV rank
    let hdr_rank = if rel.badges.dolby_vision {
        2u8
    } else if rel.badges.hdr {
        1u8
    } else {
        0u8
    };

    // 7. Audio tiebreaker (TrueHD > DD+/Atmos > Neutral > Pure DTS)
    let audio_rank = if rel.badges.truehd {
        3u8
    } else if rel.badges.ddp || rel.badges.atmos {
        2u8
    } else if rel.badges.pure_dts {
        0u8
    } else {
        1u8
    };

    (
        alive_tier,
        resolution_rank,
        tv_pack_rank,
        cn_speed_tier,
        cn_peer_count,
        is_remux_or_uhd,
        hdr_rank,
        audio_rank,
        effective_seeders,
        rel.badges.multi_indexer_count,
        rel.size_bytes,
    )
}

/// Transparent, deterministic Plan-2 comparator:
/// Alive -> Resolution (unified 4K) -> TV Pack -> Domestic China IPv6 & Live Speed -> REMUX/UHD -> HDR/DV -> Audio -> Seeders.
pub fn compare_releases_v2(
    a: &SearchRelease,
    b: &SearchRelease,
    query_wants_single_ep: bool,
) -> std::cmp::Ordering {
    release_sort_key(b, query_wants_single_ep).cmp(&release_sort_key(a, query_wants_single_ep))
}

pub async fn search_prowlarr(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    query: &str,
    cat: SearchCategory,
) -> Result<Vec<SearchRelease>, String> {
    search_prowlarr_with_options(http, cfg, query, cat, false).await
}

pub async fn search_prowlarr_with_options(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    query: &str,
    cat: SearchCategory,
    force_refresh: bool,
) -> Result<Vec<SearchRelease>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let cat_key = match cat {
        SearchCategory::All => 0u8,
        SearchCategory::Movie => 1u8,
        SearchCategory::Tv => 2u8,
    };
    let cache_key = (trimmed.to_ascii_lowercase(), cat_key);
    let cache = SEARCH_CACHE.get_or_init(|| StdRwLock::new(HashMap::new()));
    if !force_refresh {
        if let Ok(guard) = cache.read() {
            if let Some(entry) = guard.get(&cache_key) {
                if entry.fetched_at.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(entry.releases.clone());
                }
            }
        }
    }

    let key_path = cfg.resolve_config_dir().join("prowlarr").join("config.xml");
    let api_key = read_servarr_api_key(&key_path)
        .ok_or_else(|| "未读取到 Prowlarr API Key，请确认 Prowlarr 已初始化。".to_string())?;

    let url = format!("http://127.0.0.1:{}/api/v1/search", cfg.ports.prowlarr);
    let resp = http
        .get(&url)
        .header("X-Api-Key", api_key)
        .query(&[("query", trimmed), ("type", "search")])
        .timeout(SEARCH_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("Prowlarr 搜索请求失败: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Prowlarr 搜索返回 HTTP {}", resp.status()));
    }

    let raw_items: Vec<ProwlarrSearchItem> = resp
        .json()
        .await
        .map_err(|e| format!("解析 Prowlarr 搜索结果失败: {e}"))?;

    let query_wants_single_ep = is_single_episode_release(trimmed);
    let mut releases: Vec<SearchRelease> = raw_items
        .into_iter()
        .filter(|item| !item.title.trim().is_empty())
        .filter_map(|item| {
            let (is_tv, category_label) = classify_prowlarr_item(&item.title, &item.categories);
            match cat {
                SearchCategory::All => {}
                SearchCategory::Tv if !is_tv => return None,
                SearchCategory::Movie if is_tv => return None,
                _ => {}
            }

            let mut badges = parse_release_badges(&item.title);
            let indexer_name = if item.indexer.is_empty() {
                "Prowlarr".to_string()
            } else {
                item.indexer
            };
            badges.russian_dub_only =
                is_russian_dub_only_release(&item.title, &indexer_name, &badges);
            let (base_score, lg_c5_tag, lg_c5_good) = score_lg_c5_release(&item.title);
            let seeders = item.seeders.unwrap_or(0);
            let guid = if item.guid.is_empty() {
                item.title.clone()
            } else {
                item.guid
            };
            let (download_url, magnet_url, info_hash) = resolve_release_links(
                &guid,
                &item.title,
                item.download_url.as_deref(),
                item.magnet_url.as_deref(),
                item.info_hash.as_deref(),
            );
            let has_magnet = magnet_url.is_some();
            let has_torrent = download_url.is_some();
            let link_type = if has_magnet {
                "magnet".to_string()
            } else {
                "torrent".to_string()
            };
            Some(SearchRelease {
                guid,
                title: item.title,
                indexer: indexer_name,
                size_bytes: item.size,
                seeders,
                download_url,
                magnet_url,
                info_hash,
                has_magnet,
                has_torrent,
                link_type,
                category_label,
                is_tv,
                lg_c5_score: base_score,
                lg_c5_tag,
                lg_c5_good,
                badges,
                probe: None,
            })
        })
        .collect();

    releases = dedupe_releases_by_info_hash(releases);

    // Pre-sort with static quality + seeders so the top 16 high-quality candidates get CN IPv6 peer probed
    releases.sort_by(|a, b| compare_releases_v2(a, b, query_wants_single_ep));

    let mut scrape_hashes = Vec::new();
    let mut peer_probe_hashes = Vec::new();
    let mut seen_hashes = HashSet::new();
    for rel in &releases {
        let Some(ref h) = rel.info_hash else { continue };
        let lower = h.trim().to_ascii_lowercase();
        if lower.len() != 40 || !seen_hashes.insert(lower.clone()) {
            continue;
        }
        if scrape_hashes.len() < 65 {
            scrape_hashes.push(lower.clone());
        }
        if peer_probe_hashes.len() < 16 {
            peer_probe_hashes.push(lower);
        }
    }

    if !scrape_hashes.is_empty() {
        let probe_resp = probe_releases_health(Some(cfg), &scrape_hashes, &peer_probe_hashes).await;
        for rel in &mut releases {
            if let Some(ref h) = rel.info_hash {
                let key = h.trim().to_ascii_lowercase();
                if let Some(hit) = probe_resp.results.get(&key) {
                    rel.probe = Some(hit.clone());
                }
            }
        }
    }

    // Final deterministic Plan-2 sort with live BEP 15 seeders & domestic China IPv6 peer counts
    releases.sort_by(|a, b| compare_releases_v2(a, b, query_wants_single_ep));
    releases.truncate(200);

    if let Ok(mut guard) = cache.write() {
        if guard.len() >= SEARCH_CACHE_MAX_ENTRIES {
            let now = Instant::now();
            guard.retain(|_, v| now.duration_since(v.fetched_at) < SEARCH_CACHE_TTL);
            if guard.len() >= SEARCH_CACHE_MAX_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(
            cache_key,
            CachedSearchEntry {
                fetched_at: Instant::now(),
                releases: releases.clone(),
            },
        );
    }

    Ok(releases)
}

pub async fn grab_release_to_backend(
    backend: &DownloadBackendManager,
    cfg: &LightingConfig,
    url: &str,
    title: &str,
    category: &str,
) -> Result<String, String> {
    let cat = match category {
        "tv" | "movies" => category,
        _ => "movies",
    };
    let source = resolve_grab_source(url).await?;
    backend.add_task(cfg, source, title, cat).await
}

pub async fn grab_release_to_qb(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    url: &str,
    title: &str,
    category: &str,
) -> Result<String, String> {
    let cat = match category {
        "tv" | "movies" => category,
        _ => "movies",
    };
    match resolve_grab_source(url).await? {
        AddSource::Magnet(magnet) => {
            qb_add_url(http, cfg, &magnet, cat).await?;
            Ok(format!("已推送磁力至 qBittorrent ({cat}): {title}"))
        }
        AddSource::TorrentBytes(bytes) => {
            qb_add_torrent_bytes(http, cfg, &bytes, cat).await?;
            Ok(format!("已直传种子文件至 qBittorrent ({cat}): {title}"))
        }
        AddSource::HttpUrl(raw) => {
            qb_add_url(http, cfg, &raw, cat).await?;
            Ok(format!("已推送至 qBittorrent ({cat}): {title}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_remux_is_trusted_while_dub_only_webdl_is_flagged() {
        let remux_title = "Дюна: Часть вторая / Dune: Part Two (2024) BDRemux 2160p | 4K | HDR | Dolby Vision | Lic";
        let remux_badges = parse_release_badges(remux_title);
        assert!(remux_badges.remux);
        assert!(remux_badges.dolby_vision);
        assert!(!is_russian_dub_only_release(
            remux_title,
            "RuTor",
            &remux_badges
        ));

        let dub_title = "Дюна: Часть вторая / Dune: Part Two (2024) WEB-DL 2160p | Dub";
        let dub_badges = parse_release_badges(dub_title);
        assert!(is_russian_dub_only_release(dub_title, "RuTor", &dub_badges));

        let orig_webdl = "Дюна / Dune (2024) WEB-DL 2160p | Dub + Original | Sub";
        let orig_badges = parse_release_badges(orig_webdl);
        assert!(!is_russian_dub_only_release(
            orig_webdl,
            "NoNaMe Club",
            &orig_badges
        ));
    }

    #[test]
    fn dedupes_same_info_hash_across_multiple_indexers_and_merges_metadata() {
        let make = |indexer: &str, title: &str, seeders: u32, magnet: Option<&str>| SearchRelease {
            guid: format!("{indexer}-1"),
            title: title.to_string(),
            indexer: indexer.to_string(),
            size_bytes: 60_000_000_000,
            seeders,
            download_url: None,
            magnet_url: magnet.map(str::to_string),
            info_hash: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()),
            has_magnet: magnet.is_some(),
            has_torrent: false,
            link_type: "magnet".to_string(),
            category_label: "电影".to_string(),
            is_tv: false,
            lg_c5_score: 2000 + seeder_health_bonus(seeders),
            lg_c5_tag: "DV + TrueHD".to_string(),
            lg_c5_good: true,
            badges: parse_release_badges(title),
            probe: None,
        };
        let list = vec![
            make("RuTor", "Дюна / Dune.2024.2160p.REMUX", 40, None),
            make(
                "Knaben",
                "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.TrueHD.Atmos-FraMeSToR",
                120,
                Some("magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            ),
            make(
                "TorrentsCSV",
                "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.TrueHD.Atmos-FraMeSToR",
                95,
                Some("magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            ),
        ];
        let deduped = dedupe_releases_by_info_hash(list);
        assert_eq!(deduped.len(), 1);
        let top = &deduped[0];
        assert_eq!(top.badges.multi_indexer_count, 3);
        assert_eq!(top.seeders, 120);
        assert!(top.has_magnet);
        assert!(!contains_cyrillic(&top.title));
        assert!(top.indexer.contains("RuTor"));
        assert!(top.indexer.contains("+1 站"));
    }

    #[test]
    fn score_lg_c5_handles_dv_truehd_and_pure_dts() {
        let (s1, tag1, good1) =
            score_lg_c5_release("Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.TrueHD.Atmos.7.1");
        assert!(good1);
        assert!(s1 >= 2500);
        assert!(tag1.contains("DV + TrueHD"));

        let (s2, tag2, good2) =
            score_lg_c5_release("Interstellar.2014.2160p.UHD.BluRay.DTS-HD.MA.5.1");
        assert!(!good2);
        assert!(s2 < s1);
        assert!(s2 > 0);
        assert!(tag2.contains("DTS"));

        // High-seeder 4K DV REMUX with DTS-HD MA (e.g. Nolan UHD discs) must outrank low-seed 4K WEB-DL/MP4
        let nolan_remux =
            "The.Odyssey.2026.2160p.Hybrid.UHD.BluRay.REMUX.DV.HDR10+.MULTi.DTS.MA.H265-BTM";
        let low_seed_mp4 = "The.Odyssey.2026.2160p.Hybrid.UHD.BluRay.DV.HDR10+.DDP5.1.H265.MP4-BTM";
        let nolan_score = score_lg_c5_release(nolan_remux).0 + seeder_health_bonus(662);
        let low_seed_score = score_lg_c5_release(low_seed_mp4).0 + seeder_health_bonus(31);
        assert!(
            nolan_score > low_seed_score,
            "expected 662-seeder 4K DV REMUX DTS-MA ({nolan_score}) > 31-seeder 4K MP4 ({low_seed_score})"
        );

        // Misclassified UHD BluRay REMUX tagged as TV (5000) by Knaben must still classify as movie
        let dirty_tv_cat = vec![ProwlarrCategory {
            id: 5000,
            name: "TV".to_string(),
        }];
        let (is_tv_remux, _) = classify_prowlarr_item(nolan_remux, &dirty_tv_cat);
        assert!(!is_tv_remux);
        let (is_tv_pack, _) = classify_prowlarr_item(
            "Widow's.Bay.2026.S01.2160p.10bit.ATVP.WEBRip.DDP5.1.HEVC.x265-Vyndros",
            &dirty_tv_cat,
        );
        assert!(is_tv_pack);

        // Dual audio with TrueHD + DTS must NOT be penalized
        let (s3, _, good3) =
            score_lg_c5_release("Blade.Runner.2049.2160p.REMUX.TrueHD.Atmos.DTS-HD.MA");
        assert!(good3);
        assert!(s3 >= 2000);

        // 4K 10bit DDP5.1 full-season TV pack must outrank 720p/2160p single-episode WEB-DL DD 5 1 Atmos
        let season_4k = "Widow's.Bay.2026.S01.2160p.10bit.ATVP.WEBRip.DDP5.1.HEVC.x265-Vyndros";
        let ep_720p =
            "Widow's Bay S01E03 The Inaugural Swim 720p ATVP WEB-DL DD 5 1 Atmos H 264-playWEB";
        let ep_4k = "Widow's Bay S01E04 Beach Reads 2160p ATVP WEB-DL DD 5 1 Atmos H 265-playWEB";

        assert!(is_season_pack_release(season_4k));
        assert!(is_single_episode_release(ep_720p));
        assert!(is_single_episode_release(ep_4k));

        let season_score = score_lg_c5_release(season_4k).0 + 500 + seeder_health_bonus(74);
        let ep_720p_score = score_lg_c5_release(ep_720p).0 - 400 + seeder_health_bonus(1);
        let ep_4k_score = score_lg_c5_release(ep_4k).0 - 400 + seeder_health_bonus(3);

        assert!(
            season_score > ep_4k_score && ep_4k_score > ep_720p_score,
            "expected 4K season pack ({season_score}) > 4K single ep ({ep_4k_score}) > 720p single ep ({ep_720p_score})"
        );
    }

    #[test]
    fn compare_releases_v2_ranks_4k_domestic_ipv6_first_and_sinks_dead_torrents() {
        let make = |title: &str,
                    seeders: u32,
                    size_bytes: u64,
                    probe: Option<ReleaseProbeResult>| SearchRelease {
            guid: title.to_string(),
            title: title.to_string(),
            indexer: "Knaben".to_string(),
            size_bytes,
            seeders,
            download_url: None,
            magnet_url: Some("magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
            info_hash: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
            has_magnet: true,
            has_torrent: false,
            link_type: "magnet".into(),
            category_label: "电影".into(),
            is_tv: false,
            lg_c5_score: 0,
            lg_c5_tag: String::new(),
            lg_c5_good: true,
            badges: parse_release_badges(title),
            probe,
        };
        let mk_probe = |live: u32, cn: u32, cmcc: u32, tier: &str| {
            Some(ReleaseProbeResult {
                info_hash: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                live_seeders: live,
                live_leechers: 10,
                live_completed: 100,
                trackers_responded: 3,
                peer_probed: true,
                sampled_peers: 30,
                ipv4_peers: 15,
                ipv6_peers: 15,
                cn_ipv6_peers: cn,
                cmcc_ipv6_peers: cmcc,
                speed_tier: tier.into(),
                speed_label: String::new(),
            })
        };

        let dead_truehd = make(
            "The.Odyssey.2026.2160p.UHD.BluRay.TrueHD.Atmos-CHDBits",
            18,
            100_000_000_000,
            mk_probe(0, 0, 0, "dead"),
        );
        let overseas_remux = make(
            "The.Odyssey.2026.2160p.UHD.BluRay.REMUX.DV.DTS.MA-BTM",
            662,
            97_000_000_000,
            mk_probe(679, 0, 0, "blazing"),
        );
        let cmcc_4k = make(
            "The.Odyssey.2026.2160p.UHD.BluRay.x265.DV.DTS-HD.MA-r00t",
            473,
            26_000_000_000,
            mk_probe(473, 3, 3, "blazing"),
        );
        let cn_1080p = make(
            "The.Odyssey.2026.1080p.BluRay.x264-Group",
            900,
            12_000_000_000,
            mk_probe(900, 5, 5, "blazing"),
        );

        let mut list = [dead_truehd, cn_1080p, overseas_remux, cmcc_4k];
        list.sort_by(|a, b| compare_releases_v2(a, b, false));
        assert!(list[0].title.contains("r00t"));
        assert!(list[1].title.contains("REMUX"));
        assert!(list[2].title.contains("1080p"));
        assert!(list[3].title.contains("CHDBits"));
    }

    #[test]
    fn resolve_release_links_synthesizes_magnet_from_info_hash_and_fallbacks() {
        let hash = "3A9C7D14E5F802B19A6C4D8E2F107B3C9D5E1A44";
        let (dl, mag, norm_hash) = resolve_release_links(
            "guid-1",
            "Dune Part Two 2160p",
            Some("http://127.0.0.1:9696/1/download?id=1"),
            None,
            Some(hash),
        );
        assert_eq!(dl.as_deref(), Some("http://127.0.0.1:9696/1/download?id=1"));
        assert_eq!(
            norm_hash.as_deref(),
            Some("3a9c7d14e5f802b19a6c4d8e2f107b3c9d5e1a44")
        );
        let mag_str = mag.expect("magnet should be synthesized from infoHash");
        let expected_prefix = "magnet:?xt=urn:btih:3a9c7d14e5f802b19a6c4d8e2f107b3c9d5e1a44";
        assert!(mag_str.starts_with(expected_prefix));
        assert!(mag_str.contains("&dn=Dune%20Part%20Two%202160p"));

        // Fallback when custom indexer places magnet URI inside guid
        let (dl2, mag2, _) = resolve_release_links(
            "magnet:?xt=urn:btih:7c21b09e4a1f88c3d209e4b5a7c18f0e2d4a6c91",
            "Sample",
            None,
            None,
            None,
        );
        assert!(dl2.is_none());
        assert_eq!(
            mag2.as_deref(),
            Some("magnet:?xt=urn:btih:7c21b09e4a1f88c3d209e4b5a7c18f0e2d4a6c91")
        );

        // Fallback when custom indexer puts magnet URI inside downloadUrl
        let (dl3, mag3, _) = resolve_release_links(
            "guid-3",
            "Sample",
            Some("MAGNET:?xt=urn:btih:1234"),
            None,
            None,
        );
        assert!(dl3.is_none());
        assert_eq!(mag3.as_deref(), Some("MAGNET:?xt=urn:btih:1234"));
    }

    #[test]
    fn torrent_payload_validation_and_multipart_body() {
        let fake_torrent = b"d8:announce15:http://test.com4:infod4:name4:testee";
        assert!(is_valid_torrent_payload(fake_torrent));
        assert!(!is_valid_torrent_payload(b"<html>Login required</html>"));

        let body = build_torrent_multipart_body("BOUND", fake_torrent, "movies");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("--BOUND\r\n"));
        assert!(text.contains("name=\"torrents\"; filename=\"release.torrent\""));
        assert!(text.contains("Content-Type: application/x-bittorrent"));
        assert!(text.contains("name=\"category\"\r\n\r\nmovies\r\n"));
        assert!(text.ends_with("--BOUND--\r\n"));
    }
}
