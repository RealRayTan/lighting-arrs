//! Lightweight TMDB v3/v4 proxy with official Clearlogo enrichment,
//! multi-backdrop rotation, platform/studio discovery, and in-memory TTL cache.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, Semaphore};

const TMDB_BASE: &str = "https://api.themoviedb.org/3";
const CACHE_TTL: Duration = Duration::from_secs(20 * 60);
const IMG_CACHE_TTL: Duration = Duration::from_secs(2 * 60 * 60);
const IMG_CACHE_MAX_ENTRIES: usize = 160;
const IMG_CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_CONCURRENT_ARTWORK_FETCHES: usize = 8;
const MAX_CONCURRENT_IMAGE_FETCHES: usize = 12;

struct CacheEntry {
    expires: Instant,
    payload: serde_json::Value,
}

#[derive(Clone)]
struct CachedImage {
    expires: Instant,
    last_used: Instant,
    content_type: String,
    bytes: Arc<[u8]>,
}

pub struct TmdbClient {
    http: reqwest::Client,
    cache: RwLock<HashMap<String, CacheEntry>>,
    img_cache: RwLock<HashMap<String, CachedImage>>,
    artwork_sem: Arc<Semaphore>,
    img_sem: Arc<Semaphore>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaCard {
    pub id: u64,
    pub kind: String, // "movie" | "tv" | "person"
    pub title: String,
    pub original_title: String,
    pub year: String,
    pub rating: f64,
    pub overview: String,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub logo_path: Option<String>,
    pub extra_backdrops: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeDiscoverPayload {
    pub configured: bool,
    pub hero: Vec<MediaCard>,
    pub featured_landscape: Vec<MediaCard>,
    pub trending: Vec<MediaCard>,
    pub movies: Vec<MediaCard>,
    pub tv: Vec<MediaCard>,
    pub top_rated: Vec<MediaCard>,
}

impl Default for TmdbClient {
    fn default() -> Self {
        Self::new()
    }
}

impl TmdbClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .user_agent("LightingArrs/1.1")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            cache: RwLock::new(HashMap::new()),
            img_cache: RwLock::new(HashMap::new()),
            artwork_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_ARTWORK_FETCHES)),
            img_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_IMAGE_FETCHES)),
        }
    }

    pub async fn clear_cache(&self) {
        self.cache.write().await.clear();
    }

    async fn get_json(
        &self,
        api_key: &str,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<serde_json::Value, String> {
        let cache_key = format!(
            "{path}?{}",
            params
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&")
        );

        {
            let guard = self.cache.read().await;
            if let Some(entry) = guard.get(&cache_key) {
                if Instant::now() < entry.expires {
                    return Ok(entry.payload.clone());
                }
            }
        }

        let url = format!("{TMDB_BASE}{path}");
        let trimmed = api_key.trim();
        let is_v4_jwt = trimmed.starts_with("eyJ") && trimmed.len() > 60;

        let mut attempt = 0u8;
        let resp = loop {
            let mut req = self.http.get(&url);
            let mut query: Vec<(String, String)> = params
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();

            if is_v4_jwt {
                req = req.bearer_auth(trimmed);
            } else {
                query.push(("api_key".to_string(), trimmed.to_string()));
            }

            let resp = req
                .query(&query)
                .send()
                .await
                .map_err(|e| format!("无法连接 TMDB（请检查代理分流）: {e}"))?;

            if resp.status().as_u16() == 429 && attempt == 0 {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(650)).await;
                continue;
            }
            break resp;
        };

        if !resp.status().is_success() {
            let status = resp.status();
            return Err(if status.as_u16() == 401 {
                "TMDB API Key 无效或已过期，请在设置中核对。".to_string()
            } else {
                format!("TMDB 返回 HTTP {status}")
            });
        }

        let json: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("解析 TMDB 响应失败: {e}"))?;

        {
            let mut guard = self.cache.write().await;
            if guard.len() > 300 {
                let now = Instant::now();
                guard.retain(|_, v| now < v.expires);
            }
            guard.insert(
                cache_key,
                CacheEntry {
                    expires: Instant::now() + CACHE_TTL,
                    payload: json.clone(),
                },
            );
        }

        Ok(json)
    }

    /// Fetches transparent official title logo (`clearlogo`), strict zh-CN/en poster,
    /// and textless alternate backdrops (strictly excluding Traditional Chinese HK/TW artwork).
    async fn fetch_artwork(
        &self,
        api_key: &str,
        kind: &str,
        id: u64,
    ) -> (Option<String>, Option<String>, Vec<String>) {
        let Ok(_permit) = self.artwork_sem.clone().acquire_owned().await else {
            return (None, None, Vec::new());
        };
        let normalized = if kind == "tv" { "tv" } else { "movie" };
        let path = format!("/{normalized}/{id}/images");
        let Ok(val) = self
            .get_json(
                api_key,
                &path,
                &[("include_image_language", "zh-CN,en,null")],
            )
            .await
        else {
            return (None, None, Vec::new());
        };
        (
            pick_best_logo(&val),
            pick_best_poster(&val),
            pick_extra_backdrops(&val),
        )
    }

    async fn enrich_cards_artwork(&self, api_key: &str, cards: &mut [MediaCard], limit: usize) {
        let count = cards.len().min(limit);
        let futs = (0..count).map(|i| {
            let kind = cards[i].kind.clone();
            let id = cards[i].id;
            async move { (i, self.fetch_artwork(api_key, &kind, id).await) }
        });
        for (idx, (logo, poster, backdrops)) in join_all(futs).await {
            cards[idx].logo_path = logo;
            if let Some(p) = poster {
                cards[idx].poster_path = Some(p);
            }
            if let Some(first_clean_bg) = backdrops.first() {
                cards[idx].backdrop_path = Some(first_clean_bg.clone());
            }
            cards[idx].extra_backdrops = backdrops;
        }
    }

    pub async fn fetch_home(&self, api_key: &str) -> Result<HomeDiscoverPayload, String> {
        let (tr_res, mov_res, tv_res, top_res) = tokio::join!(
            self.get_json(api_key, "/trending/all/week", &[("language", "zh-CN")]),
            self.get_json(api_key, "/movie/popular", &[("language", "zh-CN")]),
            self.get_json(api_key, "/tv/popular", &[("language", "zh-CN")]),
            self.get_json(api_key, "/movie/top_rated", &[("language", "zh-CN")]),
        );

        let mut trending = parse_card_list(&tr_res?, None);
        let mut movies = parse_card_list(&mov_res.unwrap_or_default(), Some("movie"));
        let mut tv = parse_card_list(&tv_res.unwrap_or_default(), Some("tv"));
        let mut top_rated = parse_card_list(&top_res.unwrap_or_default(), Some("movie"));

        // Hero candidates: items with widescreen backdrop + overview
        let mut hero: Vec<MediaCard> = trending
            .iter()
            .filter(|c| c.backdrop_path.is_some() && !c.overview.is_empty())
            .take(6)
            .cloned()
            .collect();

        // Featured 16:9 landscape row (Apple TV "Up Next / Featured" visual rhythm)
        let mut featured_landscape: Vec<MediaCard> = trending
            .iter()
            .filter(|c| c.backdrop_path.is_some())
            .skip(1)
            .take(10)
            .cloned()
            .collect();

        // Concurrently fetch strict zh-CN / en official logos, posters & textless backdrops
        tokio::join!(
            self.enrich_cards_artwork(api_key, &mut hero, 6),
            self.enrich_cards_artwork(api_key, &mut featured_landscape, 10),
            self.enrich_cards_artwork(api_key, &mut movies, 12),
            self.enrich_cards_artwork(api_key, &mut tv, 10),
            self.enrich_cards_artwork(api_key, &mut top_rated, 12),
        );

        // Propagate enriched logos back to trending list where IDs match
        let logo_map: HashMap<(String, u64), (Option<String>, Vec<String>)> = hero
            .iter()
            .chain(featured_landscape.iter())
            .map(|c| {
                (
                    (c.kind.clone(), c.id),
                    (c.logo_path.clone(), c.extra_backdrops.clone()),
                )
            })
            .collect();
        for c in &mut trending {
            if let Some((logo, bgs)) = logo_map.get(&(c.kind.clone(), c.id)) {
                c.logo_path = logo.clone();
                c.extra_backdrops = bgs.clone();
            }
        }

        Ok(HomeDiscoverPayload {
            configured: true,
            hero,
            featured_landscape,
            trending,
            movies,
            tv,
            top_rated,
        })
    }

    /// Discovers titles by curated studio / streaming brand (Apple TV+, HBO, A24, Netflix, Disney+).
    pub async fn fetch_brand(&self, api_key: &str, brand: &str) -> Result<Vec<MediaCard>, String> {
        let (path, forced_kind, extra_params): (&str, &str, Vec<(&str, &str)>) = match brand {
            "apple" => (
                "/discover/tv",
                "tv",
                vec![("with_networks", "2552"), ("sort_by", "popularity.desc")],
            ),
            "hbo" => (
                "/discover/tv",
                "tv",
                vec![("with_networks", "49"), ("sort_by", "popularity.desc")],
            ),
            "netflix" => (
                "/discover/tv",
                "tv",
                vec![("with_networks", "213"), ("sort_by", "popularity.desc")],
            ),
            "disney" => (
                "/discover/movie",
                "movie",
                vec![
                    ("with_companies", "2|3|420"),
                    ("sort_by", "popularity.desc"),
                ],
            ),
            "a24" => (
                "/discover/movie",
                "movie",
                vec![("with_companies", "41077"), ("sort_by", "vote_count.desc")],
            ),
            "scifi" => (
                "/discover/movie",
                "movie",
                vec![
                    ("with_genres", "878"),
                    ("vote_count.gte", "1000"),
                    ("sort_by", "vote_average.desc"),
                ],
            ),
            _ => (
                "/movie/popular",
                "movie",
                vec![("sort_by", "popularity.desc")],
            ),
        };

        let mut params = vec![("language", "zh-CN")];
        params.extend(extra_params);
        let val = self.get_json(api_key, path, &params).await?;
        let mut cards = parse_card_list(&val, Some(forced_kind));
        self.enrich_cards_artwork(api_key, &mut cards, 20).await;
        Ok(cards)
    }

    pub async fn search_multi(&self, api_key: &str, query: &str) -> Result<Vec<MediaCard>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        // Smart brand keyword shortcut (inspired by "HBO & Disney" smart query)
        let lower = trimmed.to_ascii_lowercase();
        let brand_alias = match lower.as_str() {
            "apple" | "apple tv" | "apple tv+" | "appletv" => Some("apple"),
            "hbo" | "hbo max" | "max" => Some("hbo"),
            "a24" => Some("a24"),
            "netflix" | "网飞" => Some("netflix"),
            "disney" | "disney+" | "迪士尼" | "皮克斯" => Some("disney"),
            _ => None,
        };
        if let Some(b) = brand_alias {
            return self.fetch_brand(api_key, b).await;
        }

        let val = self
            .get_json(
                api_key,
                "/search/multi",
                &[
                    ("query", trimmed),
                    ("language", "zh-CN"),
                    ("include_adult", "false"),
                ],
            )
            .await?;
        Ok(parse_card_list(&val, None))
    }

    pub async fn fetch_title_detail(
        &self,
        api_key: &str,
        kind: &str,
        id: u64,
    ) -> Result<serde_json::Value, String> {
        let normalized = match kind {
            "tv" => "tv",
            _ => "movie",
        };
        let path = format!("/{normalized}/{id}");
        let val = self
            .get_json(
                api_key,
                &path,
                &[
                    ("language", "zh-CN"),
                    ("append_to_response", "credits,videos,external_ids,images"),
                    ("include_image_language", "zh-CN,en,null"),
                ],
            )
            .await?;

        let title = val
            .get("title")
            .or_else(|| val.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let original_title = val
            .get("original_title")
            .or_else(|| val.get("original_name"))
            .and_then(|v| v.as_str())
            .unwrap_or(&title)
            .to_string();
        let date = val
            .get("release_date")
            .or_else(|| val.get("first_air_date"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let year = date.chars().take(4).collect::<String>();

        let genres: Vec<String> = val
            .get("genres")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|g| g.get("name").and_then(|n| n.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let runtime = val.get("runtime").and_then(|v| v.as_u64()).or_else(|| {
            val.get("episode_run_time")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_u64())
        });

        let director = val
            .get("credits")
            .and_then(|c| c.get("crew"))
            .and_then(|a| a.as_array())
            .and_then(|crew| {
                crew.iter().find(|p| {
                    p.get("job")
                        .and_then(|j| j.as_str())
                        .map(|j| j == "Director")
                        .unwrap_or(false)
                })
            })
            .map(|p| {
                serde_json::json!({
                    "id": p.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
                    "name": p.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                    "profilePath": p.get("profile_path").and_then(|v| v.as_str()),
                })
            });

        let cast: Vec<serde_json::Value> = val
            .get("credits")
            .and_then(|c| c.get("cast"))
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .take(10)
                    .map(|p| {
                        serde_json::json!({
                            "id": p.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
                            "name": p.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                            "character": p.get("character").and_then(|v| v.as_str()).unwrap_or(""),
                            "profilePath": p.get("profile_path").and_then(|v| v.as_str()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let seasons: Vec<serde_json::Value> = val
            .get("seasons")
            .and_then(|s| s.as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|s| s.get("season_number").and_then(|v| v.as_i64()).unwrap_or(0) > 0)
                    .map(|s| {
                        serde_json::json!({
                            "seasonNumber": s.get("season_number").and_then(|v| v.as_u64()).unwrap_or(1),
                            "name": s.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                            "episodeCount": s.get("episode_count").and_then(|v| v.as_u64()).unwrap_or(0),
                            "airDate": s.get("air_date").and_then(|v| v.as_str()).unwrap_or(""),
                            "posterPath": s.get("poster_path").and_then(|v| v.as_str()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let trailer_key = val
            .get("videos")
            .and_then(|v| v.get("results"))
            .and_then(|a| a.as_array())
            .and_then(|arr| {
                arr.iter()
                    .find(|v| {
                        v.get("site").and_then(|s| s.as_str()) == Some("YouTube")
                            && v.get("type").and_then(|t| t.as_str()) == Some("Trailer")
                    })
                    .or_else(|| {
                        arr.iter()
                            .find(|v| v.get("site").and_then(|s| s.as_str()) == Some("YouTube"))
                    })
            })
            .and_then(|v| v.get("key").and_then(|k| k.as_str()))
            .map(String::from);

        let imdb_id = val
            .get("external_ids")
            .and_then(|e| e.get("imdb_id"))
            .and_then(|v| v.as_str())
            .map(String::from);

        let logo_path = val.get("images").and_then(pick_best_logo);
        let preferred_poster = val.get("images").and_then(pick_best_poster).or_else(|| {
            val.get("poster_path")
                .and_then(|v| v.as_str())
                .map(String::from)
        });
        let extra_backdrops = val
            .get("images")
            .map(pick_extra_backdrops)
            .unwrap_or_default();
        let preferred_backdrop = extra_backdrops.first().cloned().or_else(|| {
            val.get("backdrop_path")
                .and_then(|v| v.as_str())
                .map(String::from)
        });

        Ok(serde_json::json!({
            "id": id,
            "kind": normalized,
            "title": title,
            "originalTitle": original_title,
            "year": year,
            "rating": val.get("vote_average").and_then(|v| v.as_f64()).unwrap_or(0.0),
            "voteCount": val.get("vote_count").and_then(|v| v.as_u64()).unwrap_or(0),
            "overview": val.get("overview").and_then(|v| v.as_str()).unwrap_or(""),
            "tagline": val.get("tagline").and_then(|v| v.as_str()).unwrap_or(""),
            "posterPath": preferred_poster,
            "backdropPath": preferred_backdrop,
            "logoPath": logo_path,
            "extraBackdrops": extra_backdrops,
            "runtime": runtime,
            "genres": genres,
            "director": director,
            "cast": cast,
            "seasons": seasons,
            "trailerKey": trailer_key,
            "imdbId": imdb_id,
        }))
    }

    pub async fn fetch_person_detail(
        &self,
        api_key: &str,
        id: u64,
    ) -> Result<serde_json::Value, String> {
        let path = format!("/person/{id}");
        let val = self
            .get_json(
                api_key,
                &path,
                &[
                    ("language", "zh-CN"),
                    ("append_to_response", "combined_credits"),
                ],
            )
            .await?;

        let mut known_for: Vec<MediaCard> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for bucket in ["crew", "cast"] {
            if let Some(arr) = val
                .get("combined_credits")
                .and_then(|c| c.get(bucket))
                .and_then(|a| a.as_array())
            {
                let mut sorted: Vec<&serde_json::Value> = arr.iter().collect();
                sorted.sort_by(|a, b| {
                    let pa = a.get("popularity").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let pb = b.get("popularity").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
                });
                for item in sorted {
                    if let Some(card) = parse_card(item, None) {
                        if card.kind != "person" && seen.insert((card.kind.clone(), card.id)) {
                            known_for.push(card);
                        }
                    }
                    if known_for.len() >= 18 {
                        break;
                    }
                }
            }
            if known_for.len() >= 18 {
                break;
            }
        }

        Ok(serde_json::json!({
            "id": id,
            "name": val.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            "department": val.get("known_for_department").and_then(|v| v.as_str()).unwrap_or(""),
            "biography": val.get("biography").and_then(|v| v.as_str()).unwrap_or(""),
            "birthday": val.get("birthday").and_then(|v| v.as_str()),
            "placeOfBirth": val.get("place_of_birth").and_then(|v| v.as_str()),
            "profilePath": val.get("profile_path").and_then(|v| v.as_str()),
            "knownFor": known_for,
        }))
    }

    /// Same-origin TMDB image proxy with bounded in-memory LRU/TTL cache and
    /// concurrency limiting so repeated brand/view switches are instant with zero CORS tainting.
    pub async fn fetch_image(&self, size: &str, file: &str) -> Result<(Vec<u8>, String), String> {
        const ALLOWED_SIZES: &[&str] =
            &["w185", "w300", "w342", "w500", "w780", "w1280", "original"];
        if !ALLOWED_SIZES.contains(&size) {
            return Err("invalid TMDB image size".to_string());
        }
        let clean_file = file.trim_start_matches('/');
        if clean_file.is_empty()
            || clean_file.len() > 128
            || clean_file.contains("..")
            || !clean_file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            return Err("invalid TMDB image filename".to_string());
        }

        let cache_key = format!("{size}/{clean_file}");
        let now = Instant::now();
        {
            let mut guard = self.img_cache.write().await;
            if let Some(hit) = guard.get_mut(&cache_key) {
                if hit.expires > now {
                    hit.last_used = now;
                    return Ok((hit.bytes.to_vec(), hit.content_type.clone()));
                }
            }
        }

        let _permit = self
            .img_sem
            .acquire()
            .await
            .map_err(|_| "image semaphore closed".to_string())?;

        // Re-check cache after acquiring semaphore in case a concurrent caller populated it.
        {
            let guard = self.img_cache.read().await;
            if let Some(hit) = guard.get(&cache_key) {
                if hit.expires > Instant::now() {
                    return Ok((hit.bytes.to_vec(), hit.content_type.clone()));
                }
            }
        }

        let url = format!("https://image.tmdb.org/t/p/{size}/{clean_file}");
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("TMDB image request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("TMDB image HTTP {}", resp.status().as_u16()));
        }
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("TMDB image read failed: {e}"))?;
        let vec = bytes.to_vec();

        // Store in bounded in-memory image cache
        if vec.len() <= 4 * 1024 * 1024 {
            let mut guard = self.img_cache.write().await;
            let now = Instant::now();
            guard.retain(|_, v| v.expires > now);

            let mut total_bytes: usize = guard.values().map(|v| v.bytes.len()).sum();
            while (guard.len() >= IMG_CACHE_MAX_ENTRIES
                || total_bytes + vec.len() > IMG_CACHE_MAX_BYTES)
                && !guard.is_empty()
            {
                if let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, v)| v.last_used)
                    .map(|(k, _)| k.clone())
                {
                    if let Some(removed) = guard.remove(&oldest_key) {
                        total_bytes = total_bytes.saturating_sub(removed.bytes.len());
                    }
                } else {
                    break;
                }
            }

            let shared: Arc<[u8]> = Arc::from(vec.as_slice());
            guard.insert(
                cache_key,
                CachedImage {
                    expires: now + IMG_CACHE_TTL,
                    last_used: now,
                    content_type: content_type.clone(),
                    bytes: shared,
                },
            );
        }

        Ok((vec, content_type))
    }
}

/// Scores TMDB image language strictly preferring community-verified Mainland Simplified Chinese
/// (`zh-CN` with `vote_count > 0`), falling back to English (`en`), then unverified `zh-CN` only
/// when no English artwork exists, then language-neutral (`null`), and REJECTING `zh-HK`/`zh-TW`.
///
/// Rationale: on TMDB, Taiwan/HK users frequently upload Traditional Chinese logos/posters (e.g.
/// "月光下的藍色男孩", "燈塔", "恐怖X檔案") mislabeled as `iso_3166_1 = "CN"` with `vote_count = 0`.
/// Requiring `vote_count > 0` for `zh-CN` to beat `en` keeps genuine Mainland theatrical releases
/// while preventing mislabeled Traditional Chinese uploads from overriding crisp official English logos.
fn score_cn_or_en_lang(item: &serde_json::Value) -> Option<i32> {
    let lang = item.get("iso_639_1").and_then(|v| v.as_str()).unwrap_or("");
    let country = item
        .get("iso_3166_1")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let vote_count = item.get("vote_count").and_then(|v| v.as_u64()).unwrap_or(0);
    let vote_avg = item
        .get("vote_average")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    match lang {
        "zh" => {
            if country.eq_ignore_ascii_case("CN") {
                if vote_count > 0 || vote_avg > 0.0 {
                    Some(30)
                } else {
                    // Unverified 0-vote zh-CN upload: only use if no English artwork exists
                    Some(12)
                }
            } else {
                // Reject Traditional Chinese (HK / TW) and unspecified zh artwork
                None
            }
        }
        "en" => Some(20),
        "" => Some(10),
        _ => None,
    }
}

/// Picks the crispest transparent PNG title logo: strictly `zh-CN` first, else `en`, never HK/TW.
fn pick_best_logo(images: &serde_json::Value) -> Option<String> {
    let logos = images.get("logos")?.as_array()?;
    let mut best: Option<(i32, f64, String)> = None;

    for item in logos {
        let Some(fp) = item.get("file_path").and_then(|v| v.as_str()) else {
            continue;
        };
        if fp.ends_with(".svg") {
            continue;
        }
        let Some(lang_rank) = score_cn_or_en_lang(item) else {
            continue;
        };
        let aspect = item
            .get("aspect_ratio")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        let wide_bonus = if (1.4..=6.0).contains(&aspect) { 5 } else { 0 };
        let votes = item
            .get("vote_average")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let total_rank = lang_rank + wide_bonus;

        let replace = match &best {
            None => true,
            Some((br, bv, _)) => total_rank > *br || (total_rank == *br && votes > *bv),
        };
        if replace {
            best = Some((total_rank, votes, fp.to_string()));
        }
    }

    best.map(|(_, _, fp)| fp)
}

/// Picks the cleanest poster: strictly `zh-CN` first, else `en`, else textless, never HK/TW.
fn pick_best_poster(images: &serde_json::Value) -> Option<String> {
    let posters = images.get("posters")?.as_array()?;
    let mut best: Option<(i32, f64, String)> = None;

    for item in posters {
        let Some(fp) = item.get("file_path").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(lang_rank) = score_cn_or_en_lang(item) else {
            continue;
        };
        let votes = item
            .get("vote_average")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let replace = match &best {
            None => true,
            Some((br, bv, _)) => lang_rank > *br || (lang_rank == *br && votes > *bv),
        };
        if replace {
            best = Some((lang_rank, votes, fp.to_string()));
        }
    }

    best.map(|(_, _, fp)| fp)
}

/// Picks up to 5 clean textless widescreen backdrops for subtle artwork variety.
fn pick_extra_backdrops(images: &serde_json::Value) -> Vec<String> {
    let Some(bgs) = images.get("backdrops").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    bgs.iter()
        .filter(|b| b.get("iso_639_1").map(|v| v.is_null()).unwrap_or(true))
        .filter_map(|b| {
            b.get("file_path")
                .and_then(|v| v.as_str())
                .map(String::from)
        })
        .take(5)
        .collect()
}

fn parse_card_list(val: &serde_json::Value, forced_kind: Option<&str>) -> Vec<MediaCard> {
    val.get("results")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| parse_card(item, forced_kind))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_card(item: &serde_json::Value, forced_kind: Option<&str>) -> Option<MediaCard> {
    let id = item.get("id")?.as_u64()?;
    let kind = forced_kind
        .map(String::from)
        .or_else(|| {
            item.get("media_type")
                .and_then(|v| v.as_str())
                .map(String::from)
        })
        .unwrap_or_else(|| {
            if item.get("first_air_date").is_some() {
                "tv".to_string()
            } else {
                "movie".to_string()
            }
        });

    let title = item
        .get("title")
        .or_else(|| item.get("name"))
        .and_then(|v| v.as_str())?
        .to_string();
    let original_title = item
        .get("original_title")
        .or_else(|| item.get("original_name"))
        .and_then(|v| v.as_str())
        .unwrap_or(&title)
        .to_string();
    let date = item
        .get("release_date")
        .or_else(|| item.get("first_air_date"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let year = date.chars().take(4).collect::<String>();
    let poster_path = item
        .get("poster_path")
        .or_else(|| item.get("profile_path"))
        .and_then(|v| v.as_str())
        .map(String::from);
    let backdrop_path = item
        .get("backdrop_path")
        .and_then(|v| v.as_str())
        .map(String::from);

    Some(MediaCard {
        id,
        kind,
        title,
        original_title,
        year,
        rating: item
            .get("vote_average")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0),
        overview: item
            .get("overview")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        poster_path,
        backdrop_path,
        logo_path: None,
        extra_backdrops: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_selection_strictly_prefers_zh_cn_then_en_and_rejects_hk_tw() {
        // Case 1: Verified CN (vote_count > 0) beats EN and rejects HK/TW
        let images_with_cn = serde_json::json!({
            "logos": [
                { "iso_639_1": "zh", "iso_3166_1": "HK", "file_path": "/hk.png", "vote_average": 9.9, "vote_count": 5, "aspect_ratio": 2.5 },
                { "iso_639_1": "zh", "iso_3166_1": "TW", "file_path": "/tw.png", "vote_average": 9.5, "vote_count": 4, "aspect_ratio": 2.5 },
                { "iso_639_1": "en", "iso_3166_1": "US", "file_path": "/en.png", "vote_average": 8.0, "vote_count": 3, "aspect_ratio": 2.5 },
                { "iso_639_1": "zh", "iso_3166_1": "CN", "file_path": "/cn.png", "vote_average": 5.0, "vote_count": 2, "aspect_ratio": 2.5 }
            ]
        });
        assert_eq!(pick_best_logo(&images_with_cn).as_deref(), Some("/cn.png"));

        // Case 2: Unverified 0-vote zh-CN upload (often mislabeled TW/HK) falls back to EN
        let images_unverified_cn = serde_json::json!({
            "logos": [
                { "iso_639_1": "zh", "iso_3166_1": "CN", "file_path": "/mislabeled_tw.png", "vote_average": 0.0, "vote_count": 0, "aspect_ratio": 4.8 },
                { "iso_639_1": "en", "iso_3166_1": "US", "file_path": "/official_en.png", "vote_average": 3.3, "vote_count": 2, "aspect_ratio": 4.0 }
            ]
        });
        assert_eq!(
            pick_best_logo(&images_unverified_cn).as_deref(),
            Some("/official_en.png")
        );

        // Case 3: Only HK/TW and EN exist (no CN) -> must fall back to EN, never HK/TW
        let images_no_cn = serde_json::json!({
            "logos": [
                { "iso_639_1": "zh", "iso_3166_1": "HK", "file_path": "/hk.png", "vote_average": 9.9, "vote_count": 3, "aspect_ratio": 2.5 },
                { "iso_639_1": "zh", "iso_3166_1": "TW", "file_path": "/tw.png", "vote_average": 9.5, "vote_count": 2, "aspect_ratio": 2.5 },
                { "iso_639_1": "en", "iso_3166_1": "US", "file_path": "/en.png", "vote_average": 4.0, "vote_count": 1, "aspect_ratio": 2.5 }
            ]
        });
        assert_eq!(pick_best_logo(&images_no_cn).as_deref(), Some("/en.png"));
    }
}
