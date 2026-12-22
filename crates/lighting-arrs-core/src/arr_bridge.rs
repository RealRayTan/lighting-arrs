use std::fmt::Write as _;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::api_keys::read_servarr_api_key;
use crate::state::LightingConfig;

const QUICK_API_TIMEOUT: Duration = Duration::from_secs(3);
const SEARCH_API_TIMEOUT: Duration = Duration::from_secs(15);
const PROXY_RESOLVE_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_TORRENT_BYTES: usize = 16 * 1024 * 1024;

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
pub struct DownloadDeckSnapshot {
    pub online: bool,
    pub down_bps: u64,
    pub up_bps: u64,
    pub tasks: Vec<DownloadTask>,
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
}

// ---------------------------------------------------------------------------
// qBittorrent Native Queue API (v5.0+ stop/start with v4.x pause/resume fallback)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct QbTransferInfo {
    #[serde(default)]
    dl_info_speed: u64,
    #[serde(default)]
    up_info_speed: u64,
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
    size: u64,
    #[serde(default)]
    total_size: u64,
    #[serde(default)]
    progress: f32,
    #[serde(default)]
    dlspeed: u64,
    #[serde(default)]
    upspeed: u64,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    state: String,
    #[serde(default)]
    num_seeds: u32,
    #[serde(default)]
    num_complete: u32,
    #[serde(default)]
    seeding_time: u64,
}

fn is_qb_paused_state(state: &str) -> bool {
    matches!(state, "pausedDL" | "pausedUP" | "stoppedDL" | "stoppedUP")
}

/// Fetches live qBittorrent transfer speeds and torrent list.
pub async fn fetch_qb_snapshot(
    http: &reqwest::Client,
    cfg: &LightingConfig,
) -> DownloadDeckSnapshot {
    let base = format!("http://127.0.0.1:{}", cfg.ports.qbittorrent);
    let transfer_fut = http
        .get(format!("{base}/api/v2/transfer/info"))
        .timeout(QUICK_API_TIMEOUT)
        .send();
    let torrents_fut = http
        .get(format!("{base}/api/v2/torrents/info"))
        .timeout(QUICK_API_TIMEOUT)
        .send();

    let (transfer_res, torrents_res) = tokio::join!(transfer_fut, torrents_fut);

    let Ok(transfer_resp) = transfer_res else {
        return DownloadDeckSnapshot::default();
    };
    let Ok(torrents_resp) = torrents_res else {
        return DownloadDeckSnapshot::default();
    };
    if !transfer_resp.status().is_success() || !torrents_resp.status().is_success() {
        return DownloadDeckSnapshot::default();
    }

    let Ok(transfer) = transfer_resp.json::<QbTransferInfo>().await else {
        return DownloadDeckSnapshot::default();
    };
    let Ok(raw_torrents) = torrents_resp.json::<Vec<QbTorrentInfo>>().await else {
        return DownloadDeckSnapshot::default();
    };

    let mut tasks: Vec<DownloadTask> = raw_torrents
        .into_iter()
        .map(|t| {
            let paused = is_qb_paused_state(&t.state);
            let size_bytes = if t.size > 0 { t.size } else { t.total_size };
            let seeds = if t.num_seeds > 0 {
                t.num_seeds
            } else {
                t.num_complete
            };
            DownloadTask {
                hash: t.hash,
                name: t.name,
                category: t.category,
                size_bytes,
                progress: t.progress.clamp(0.0, 1.0),
                dlspeed_bps: t.dlspeed,
                upspeed_bps: t.upspeed,
                eta_secs: t.eta,
                state: t.state,
                paused,
                seeds,
                seeding_time_secs: t.seeding_time,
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

    DownloadDeckSnapshot {
        online: true,
        down_bps: transfer.dl_info_speed,
        up_bps: transfer.up_info_speed,
        tasks,
    }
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
        .timeout(QUICK_API_TIMEOUT)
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
            .timeout(QUICK_API_TIMEOUT)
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
        .timeout(QUICK_API_TIMEOUT)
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
        .timeout(QUICK_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("推送任务到 qBittorrent 失败: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("qBittorrent add 返回 HTTP {}", resp.status()))
    }
}

fn build_torrent_multipart_body(boundary: &str, torrent_bytes: &[u8], category: &str) -> Vec<u8> {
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
        .timeout(QUICK_API_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("上传种子文件到 qBittorrent 失败: {e}"))?;

    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("qBittorrent add 返回 HTTP {}", resp.status()))
    }
}

fn is_magnet_uri(s: &str) -> bool {
    let prefix = s.trim().get(..7);
    prefix.is_some_and(|p| p.eq_ignore_ascii_case("magnet:"))
}

fn is_base32_byte(b: u8) -> bool {
    matches!(b.to_ascii_uppercase(), b'A'..=b'Z' | b'2'..=b'7')
}

fn normalize_info_hash(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    let len = trimmed.len();
    let is_hex = (len == 40 || len == 64) && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    let is_base32 = len == 32 && trimmed.bytes().all(is_base32_byte);
    if is_hex {
        Some(trimmed.to_ascii_lowercase())
    } else if is_base32 {
        Some(trimmed.to_ascii_uppercase())
    } else {
        None
    }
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

    (download_url, magnet_url, info_hash)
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

enum ResolvedGrab {
    Magnet(String),
    TorrentBytes(Vec<u8>),
}

async fn resolve_download_url(url: &str) -> Option<ResolvedGrab> {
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
                return Some(ResolvedGrab::Magnet(loc.to_string()));
            }
            let base = reqwest::Url::parse(&current).ok()?;
            let next = base.join(loc).ok()?;
            if is_magnet_uri(next.as_str()) {
                return Some(ResolvedGrab::Magnet(next.to_string()));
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
                return Some(ResolvedGrab::TorrentBytes(bytes.to_vec()));
            }
        }
        break;
    }
    None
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
    let ac3 = has_tok("ac3") || lower.contains("ac-3") || has_tok("dd5");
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
    }
}

/// Scores a torrent release title against LG OLED C5 + Kodi PM4K passthrough preferences.
pub fn score_lg_c5_release(title: &str) -> (i32, String, bool) {
    let lower = title.to_ascii_lowercase();
    let tokens = tokenize_release(title);
    let has_tok = |needle: &str| tokens.iter().any(|t| t == needle);
    let b = parse_release_badges(title);

    let mut score: i32 = 0;
    if b.resolution.as_deref() == Some("4K") {
        score += 300;
    }
    if b.remux {
        score += 250;
    }
    if b.truehd || (b.atmos && !b.ddp) {
        score += 1500;
    }
    if b.ddp {
        score += 500;
    }
    if b.dolby_vision {
        score += 500;
    } else if b.hdr {
        score += 150;
    }
    if b.pure_dts {
        score -= 1000;
        return (score, format!("纯 DTS 降权 ({score})"), false);
    }

    let tag = if b.dolby_vision && (b.truehd || b.atmos) {
        format!("DV + TrueHD (+{score})")
    } else if b.truehd || (b.atmos && !b.ddp) {
        format!("TrueHD Atmos (+{score})")
    } else if b.dolby_vision && b.ddp {
        format!("DV + DD+ (+{score})")
    } else if b.ddp {
        format!("DD+ / EAC3 (+{score})")
    } else if b.dolby_vision {
        format!("Dolby Vision (+{score})")
    } else {
        let is_hevc_10bit = (has_tok("hevc") || has_tok("x265") || has_tok("h265"))
            && (has_tok("10bit") || lower.contains("10-bit") || has_tok("hi10p"));
        if is_hevc_10bit {
            "HEVC 10bit 直出".to_string()
        } else if has_tok("hevc") || has_tok("x265") || has_tok("h265") {
            "HEVC 兼容直出".to_string()
        } else {
            "标准直出".to_string()
        }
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

fn classify_prowlarr_item(title: &str, categories: &[ProwlarrCategory]) -> (bool, String) {
    for c in categories {
        let name_l = c.name.to_ascii_lowercase();
        if c.id == 5070 || name_l.contains("anime") || name_l.contains("动漫") {
            return (true, "番剧 / 剧集".to_string());
        }
    }
    for c in categories {
        if (5000..6000).contains(&c.id) {
            return (true, "剧集 / 整季".to_string());
        }
        if (2000..3000).contains(&c.id) {
            return (false, "电影".to_string());
        }
    }

    let lower = title.to_ascii_lowercase();
    let looks_tv = lower.contains("s01")
        || lower.contains("s02")
        || lower.contains("s03")
        || lower.contains("season ")
        || lower.contains("complete")
        || lower.contains("lolihouse")
        || lower.contains("nyaa");
    if looks_tv {
        (true, "剧集 / 整季".to_string())
    } else {
        (false, "电影".to_string())
    }
}

pub async fn search_prowlarr(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    query: &str,
    cat: SearchCategory,
) -> Result<Vec<SearchRelease>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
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

            let badges = parse_release_badges(&item.title);
            let (lg_c5_score, lg_c5_tag, lg_c5_good) = score_lg_c5_release(&item.title);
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
                indexer: if item.indexer.is_empty() {
                    "Prowlarr".to_string()
                } else {
                    item.indexer
                },
                size_bytes: item.size,
                seeders: item.seeders.unwrap_or(0),
                download_url,
                magnet_url,
                info_hash,
                has_magnet,
                has_torrent,
                link_type,
                category_label,
                is_tv,
                lg_c5_score,
                lg_c5_tag,
                lg_c5_good,
                badges,
            })
        })
        .collect();

    releases.sort_by(|a, b| {
        b.lg_c5_good
            .cmp(&a.lg_c5_good)
            .then_with(|| b.lg_c5_score.cmp(&a.lg_c5_score))
            .then_with(|| b.seeders.cmp(&a.seeders))
    });
    releases.truncate(120);
    Ok(releases)
}

pub async fn grab_release_to_qb(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    url: &str,
    title: &str,
    category: &str,
) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("该资源缺少磁力链接或种子下载地址".to_string());
    }
    let cat = match category {
        "tv" | "movies" => category,
        _ => "movies",
    };

    if is_magnet_uri(trimmed) {
        qb_add_url(http, cfg, trimmed, cat).await?;
        return Ok(format!("已推送磁力至 qBittorrent ({cat}): {title}"));
    }

    match resolve_download_url(trimmed).await {
        Some(ResolvedGrab::Magnet(magnet)) => {
            qb_add_url(http, cfg, &magnet, cat).await?;
            Ok(format!(
                "已从代理截获磁力并推送至 qBittorrent ({cat}): {title}"
            ))
        }
        Some(ResolvedGrab::TorrentBytes(bytes)) => {
            qb_add_torrent_bytes(http, cfg, &bytes, cat).await?;
            Ok(format!("已直传种子文件至 qBittorrent ({cat}): {title}"))
        }
        None => {
            qb_add_url(http, cfg, trimmed, cat).await?;
            Ok(format!("已推送至 qBittorrent ({cat}): {title}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(s2 < 0);
        assert!(tag2.contains("DTS"));

        // Dual audio with TrueHD + DTS must NOT be penalized
        let (s3, _, good3) =
            score_lg_c5_release("Blade.Runner.2049.2160p.REMUX.TrueHD.Atmos.DTS-HD.MA");
        assert!(good3);
        assert!(s3 >= 2000);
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
