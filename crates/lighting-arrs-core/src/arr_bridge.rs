use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::api_keys::read_servarr_api_key;
use crate::state::LightingConfig;

const QUICK_API_TIMEOUT: Duration = Duration::from_secs(3);
const SEARCH_API_TIMEOUT: Duration = Duration::from_secs(15);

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
                download_url: item.download_url.filter(|s| !s.trim().is_empty()),
                magnet_url: item.magnet_url.filter(|s| !s.trim().is_empty()),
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
    releases.truncate(50);
    Ok(releases)
}

pub async fn grab_release_to_qb(
    http: &reqwest::Client,
    cfg: &LightingConfig,
    url: &str,
    title: &str,
    category: &str,
) -> Result<String, String> {
    if url.trim().is_empty() {
        return Err("该资源缺少磁力链接或种子下载地址".to_string());
    }
    let cat = match category {
        "tv" | "movies" => category,
        _ => "movies",
    };
    qb_add_url(http, cfg, url.trim(), cat).await?;
    Ok(format!("已推送至 qBittorrent ({cat}): {title}"))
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
}
