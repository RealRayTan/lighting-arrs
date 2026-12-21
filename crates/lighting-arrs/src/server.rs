//! Embedded single-binary HTTP server (`axum`) serving the cinema WebUI + JSON APIs
//! with on-demand engine cold wake and automatic idle sleep.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use lighting_arrs_core::{
    fetch_qb_snapshot, grab_release_to_qb, is_autostart_enabled, qb_delete, qb_set_paused,
    save_install_dir_pointer, search_prowlarr, set_autostart_enabled, sync_qb_categories,
    LightingConfig, SearchCategory, ServiceId, ServiceState, StackSnapshot, Supervisor,
};
use serde::Deserialize;
use tokio::sync::RwLock;
use tracing::info;

use crate::tmdb::{HomeDiscoverPayload, TmdbClient};
use crate::tray_win32::TrayHandle;

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_CSS: &str = include_str!("../web/app.css");
const APP_JS: &str = include_str!("../web/app.js");
const ICON_PNG: &[u8] = include_bytes!("../assets/icons/icon-256.png");

pub struct AppState {
    pub supervisor: Arc<Supervisor>,
    pub tmdb: Arc<TmdbClient>,
    pub tray: Arc<TrayHandle>,
    pub last_prowlarr_use: RwLock<Option<Instant>>,
    pub last_qb_busy: RwLock<Option<Instant>>,
}

impl AppState {
    pub async fn touch_prowlarr(&self) {
        *self.last_prowlarr_use.write().await = Some(Instant::now());
    }

    pub async fn touch_qb(&self) {
        *self.last_qb_busy.write().await = Some(Instant::now());
    }
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/app.css", get(serve_css))
        .route("/app.js", get(serve_js))
        .route("/icon.png", get(serve_icon))
        .route("/api/status", get(api_status))
        .route("/api/settings", post(api_save_settings))
        .route("/api/autostart", post(api_toggle_autostart))
        .route("/api/fix-posix", post(api_fix_posix))
        .route("/api/services/{target}/{action}", post(api_service_action))
        .route("/api/logs/{target}", get(api_logs))
        .route("/api/search", get(api_search))
        .route("/api/qb/snapshot", get(api_qb_snapshot))
        .route("/api/qb/grab", post(api_qb_grab))
        .route("/api/qb/pause", post(api_qb_pause))
        .route("/api/qb/delete", post(api_qb_delete))
        .route("/api/tmdb/home", get(api_tmdb_home))
        .route("/api/tmdb/brand/{brand}", get(api_tmdb_brand))
        .route("/api/tmdb/search", get(api_tmdb_search))
        .route("/api/tmdb/title/{kind}/{id}", get(api_tmdb_title))
        .route("/api/tmdb/person/{id}", get(api_tmdb_person))
        .with_state(state)
}

/// Background idle sleep watchdog: gracefully stops Prowlarr and qBittorrent when idle,
/// keeping background RAM at ~5–10 MB while preserving zero-wait cold wake on demand.
pub fn spawn_idle_watchdog(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            ticker.tick().await;
            let Some(cfg) = state.supervisor.get_config().await else {
                continue;
            };
            if cfg.idle_sleep_mins == 0 {
                continue;
            }
            let threshold = Duration::from_secs(cfg.idle_sleep_mins.saturating_mul(60));
            let statuses = state.supervisor.all_statuses().await;

            // 1. Prowlarr idle check
            let prowlarr_running = statuses
                .iter()
                .any(|s| s.id == ServiceId::Prowlarr && matches!(s.state, ServiceState::Running));
            if prowlarr_running {
                let last = *state.last_prowlarr_use.read().await;
                let idle_elapsed = match last {
                    Some(ts) => ts.elapsed(),
                    None => {
                        state.touch_prowlarr().await;
                        Duration::ZERO
                    }
                };
                if idle_elapsed >= threshold {
                    info!(
                        mins = cfg.idle_sleep_mins,
                        "Prowlarr idle threshold reached; sleeping gracefully"
                    );
                    let _ = state.supervisor.stop_service(ServiceId::Prowlarr).await;
                }
            }

            // 2. qBittorrent idle check (only sleep when 0 active/unpaused torrents)
            let qb_running = statuses.iter().any(|s| {
                s.id == ServiceId::Qbittorrent && matches!(s.state, ServiceState::Running)
            });
            if qb_running {
                let snap = fetch_qb_snapshot(state.supervisor.http_client(), &cfg).await;
                let has_active = snap
                    .tasks
                    .iter()
                    .any(|t| !t.paused && (t.progress < 0.9999 || t.dlspeed_bps > 0 || t.upspeed_bps > 0));
                if has_active {
                    state.touch_qb().await;
                } else {
                    let last = *state.last_qb_busy.read().await;
                    let idle_elapsed = match last {
                        Some(ts) => ts.elapsed(),
                        None => {
                            state.touch_qb().await;
                            Duration::ZERO
                        }
                    };
                    if idle_elapsed >= threshold {
                        info!(
                            mins = cfg.idle_sleep_mins,
                            "qBittorrent has 0 active tasks past threshold; sleeping gracefully"
                        );
                        let _ = state.supervisor.stop_service(ServiceId::Qbittorrent).await;
                    }
                }
            }
        }
    });
}

async fn serve_index() -> Response {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        INDEX_HTML,
    )
        .into_response()
}

async fn serve_css() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        APP_CSS,
    )
        .into_response()
}

async fn serve_js() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        APP_JS,
    )
        .into_response()
}

async fn serve_icon() -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        ICON_PNG,
    )
        .into_response()
}

fn json_err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": msg.into() }))).into_response()
}

async fn api_status(State(state): State<Arc<AppState>>) -> Response {
    let cfg = state.supervisor.get_config().await;
    let services = state.supervisor.all_statuses().await;
    let warnings = state.supervisor.preflight_warnings().await;
    let (media_server_name, media_server_online, media_server_url) =
        state.supervisor.probe_media_server().await;

    let snap = StackSnapshot {
        install_dir: cfg.as_ref().map(|c| c.install_dir.display().to_string()),
        install_dir_valid: cfg
            .as_ref()
            .map(|c| c.is_valid_install_layout())
            .unwrap_or(false),
        config_version: cfg.as_ref().map(|c| c.version.clone()),
        autostart_enabled: is_autostart_enabled(),
        media_server_name,
        media_server_online,
        media_server_url,
        ui_port: cfg.as_ref().map(|c| c.ui_port).unwrap_or(7860),
        idle_sleep_mins: cfg.as_ref().map(|c| c.idle_sleep_mins).unwrap_or(15),
        has_tmdb_key: cfg
            .as_ref()
            .and_then(|c| c.resolved_tmdb_key())
            .is_some(),
        movies_dir: cfg
            .as_ref()
            .map(|c| c.movies_dir.display().to_string())
            .unwrap_or_default(),
        tv_dir: cfg
            .as_ref()
            .map(|c| c.tv_dir.display().to_string())
            .unwrap_or_default(),
        upload_limit_kb: cfg.as_ref().map(|c| c.upload_limit_kb).unwrap_or(500),
        warnings,
        services,
    };

    Json(snap).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveSettingsPayload {
    install_dir: Option<String>,
    movies_dir: Option<String>,
    tv_dir: Option<String>,
    tmdb_api_key: Option<String>,
    idle_sleep_mins: Option<u64>,
    upload_limit_kb: Option<u32>,
}

async fn api_save_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SaveSettingsPayload>,
) -> Response {
    let mut cfg = match state.supervisor.get_config().await {
        Some(c) => c,
        None => {
            let dir = payload
                .install_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"D:\MediaStack"));
            match LightingConfig::from_install_dir(&dir) {
                Ok(c) => c,
                Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
            }
        }
    };

    if let Some(ref dir_str) = payload.install_dir {
        let trimmed = dir_str.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if !p.is_dir() {
                return json_err(
                    StatusCode::BAD_REQUEST,
                    format!("安装目录不存在: {}", p.display()),
                );
            }
            cfg.install_dir = p;
        }
    }
    if let Some(m) = payload.movies_dir {
        cfg.movies_dir = PathBuf::from(m.trim());
    }
    if let Some(t) = payload.tv_dir {
        cfg.tv_dir = PathBuf::from(t.trim());
    }
    if let Some(k) = payload.tmdb_api_key {
        let trimmed = k.trim();
        if trimmed == "__CLEAR__" {
            cfg.tmdb_api_key.clear();
        } else if !trimmed.is_empty() {
            cfg.tmdb_api_key = trimmed.to_string();
        }
    }
    if let Some(mins) = payload.idle_sleep_mins {
        cfg.idle_sleep_mins = mins.min(240);
    }
    if let Some(ul) = payload.upload_limit_kb {
        cfg.upload_limit_kb = ul;
    }

    if let Err(e) = cfg.save() {
        return json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("保存配置失败: {e}"));
    }
    let _ = save_install_dir_pointer(&cfg.install_dir);
    let _ = sync_qb_categories(&cfg);

    state.supervisor.set_config(cfg).await;
    state.tmdb.clear_cache().await;

    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Debug, Deserialize)]
struct AutostartPayload {
    enabled: bool,
}

async fn api_toggle_autostart(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<AutostartPayload>,
) -> Response {
    match set_autostart_enabled(payload.enabled) {
        Ok(actual) => {
            state.tray.sync_autostart(actual);
            Json(serde_json::json!({ "enabled": actual })).into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_fix_posix(State(state): State<Arc<AppState>>) -> Response {
    match state.supervisor.fix_qbittorrent_posix_io().await {
        Ok(msg) => Json(serde_json::json!({ "ok": true, "message": msg })).into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_service_action(
    State(state): State<Arc<AppState>>,
    Path((target, action)): Path<(String, String)>,
) -> Response {
    let res = if target.eq_ignore_ascii_case("all") {
        match action.as_str() {
            "start" => {
                state.touch_prowlarr().await;
                state.touch_qb().await;
                state.supervisor.start_all().await
            }
            "stop" => state.supervisor.stop_all().await,
            "restart" => {
                state.touch_prowlarr().await;
                state.touch_qb().await;
                state.supervisor.restart_all().await
            }
            _ => Err(format!("未知动作: {action}")),
        }
    } else if let Some(id) = ServiceId::from_target_str(&target) {
        match action.as_str() {
            "start" => {
                match id {
                    ServiceId::Prowlarr => state.touch_prowlarr().await,
                    ServiceId::Qbittorrent => state.touch_qb().await,
                }
                state.supervisor.start_service(id).await
            }
            "wake" => {
                match id {
                    ServiceId::Prowlarr => state.touch_prowlarr().await,
                    ServiceId::Qbittorrent => state.touch_qb().await,
                }
                state.supervisor.ensure_running(id).await
            }
            "stop" => state.supervisor.stop_service(id).await,
            "restart" => {
                match id {
                    ServiceId::Prowlarr => state.touch_prowlarr().await,
                    ServiceId::Qbittorrent => state.touch_qb().await,
                }
                state.supervisor.restart_service(id).await
            }
            _ => Err(format!("未知动作: {action}")),
        }
    } else {
        Err(format!("未知引擎: {target}"))
    };

    match res {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_logs(
    State(state): State<Arc<AppState>>,
    Path(target): Path<String>,
) -> Response {
    let Some(id) = ServiceId::from_target_str(&target) else {
        return json_err(StatusCode::BAD_REQUEST, format!("未知引擎: {target}"));
    };
    let lines = state.supervisor.get_logs(id, 200).await;
    Json(lines).into_response()
}

async fn api_search(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let query = params.get("q").map(String::as_str).unwrap_or("").trim();
    if query.is_empty() {
        return Json(Vec::<lighting_arrs_core::SearchRelease>::new()).into_response();
    }
    let cat = match params.get("category").map(String::as_str).unwrap_or("all") {
        "movie" => SearchCategory::Movie,
        "tv" => SearchCategory::Tv,
        _ => SearchCategory::All,
    };

    let Some(cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };

    // On-demand cold wake Prowlarr if sleeping/stopped
    state.touch_prowlarr().await;
    if let Err(e) = state.supervisor.ensure_running(ServiceId::Prowlarr).await {
        return json_err(StatusCode::SERVICE_UNAVAILABLE, format!("唤醒 Prowlarr 失败: {e}"));
    }

    match search_prowlarr(state.supervisor.http_client(), &cfg, query, cat).await {
        Ok(items) => {
            state.touch_prowlarr().await;
            Json(items).into_response()
        }
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_qb_snapshot(State(state): State<Arc<AppState>>) -> Response {
    let Some(cfg) = state.supervisor.get_config().await else {
        return Json(lighting_arrs_core::DownloadDeckSnapshot::default()).into_response();
    };
    let snap = fetch_qb_snapshot(state.supervisor.http_client(), &cfg).await;
    Json(snap).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GrabPayload {
    url: String,
    title: String,
    category: String,
}

async fn api_qb_grab(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<GrabPayload>,
) -> Response {
    let Some(cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };

    // On-demand cold wake qBittorrent if sleeping/stopped
    state.touch_qb().await;
    if let Err(e) = state.supervisor.ensure_running(ServiceId::Qbittorrent).await {
        return json_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("唤醒 qBittorrent 失败: {e}"),
        );
    }

    match grab_release_to_qb(
        state.supervisor.http_client(),
        &cfg,
        &payload.url,
        &payload.title,
        &payload.category,
    )
    .await
    {
        Ok(msg) => {
            state.touch_qb().await;
            Json(serde_json::json!({ "ok": true, "message": msg })).into_response()
        }
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Debug, Deserialize)]
struct PausePayload {
    hashes: String,
    paused: bool,
}

async fn api_qb_pause(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PausePayload>,
) -> Response {
    let Some(cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };
    state.touch_qb().await;
    match qb_set_paused(
        state.supervisor.http_client(),
        &cfg,
        &payload.hashes,
        payload.paused,
    )
    .await
    {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeletePayload {
    hash: String,
    delete_files: bool,
}

async fn api_qb_delete(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<DeletePayload>,
) -> Response {
    let Some(cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };
    state.touch_qb().await;
    match qb_delete(
        state.supervisor.http_client(),
        &cfg,
        &payload.hash,
        payload.delete_files,
    )
    .await
    {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn resolve_tmdb_key(state: &AppState) -> Option<String> {
    if let Some(cfg) = state.supervisor.get_config().await {
        if let Some(k) = cfg.resolved_tmdb_key() {
            return Some(k);
        }
    }
    std::env::var("TMDB_API_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

async fn api_tmdb_home(State(state): State<Arc<AppState>>) -> Response {
    let Some(key) = resolve_tmdb_key(&state).await else {
        return Json(HomeDiscoverPayload {
            configured: false,
            hero: Vec::new(),
            featured_landscape: Vec::new(),
            trending: Vec::new(),
            movies: Vec::new(),
            tv: Vec::new(),
            top_rated: Vec::new(),
        })
        .into_response();
    };

    match state.tmdb.fetch_home(&key).await {
        Ok(payload) => Json(payload).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_tmdb_brand(
    State(state): State<Arc<AppState>>,
    Path(brand): Path<String>,
) -> Response {
    let Some(key) = resolve_tmdb_key(&state).await else {
        return json_err(StatusCode::PRECONDITION_REQUIRED, "尚未配置 TMDB API Key");
    };
    match state.tmdb.fetch_brand(&key, &brand).await {
        Ok(cards) => Json(cards).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_tmdb_search(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(key) = resolve_tmdb_key(&state).await else {
        return json_err(StatusCode::PRECONDITION_REQUIRED, "尚未配置 TMDB API Key");
    };
    let q = params.get("q").map(String::as_str).unwrap_or("");
    match state.tmdb.search_multi(&key, q).await {
        Ok(list) => Json(list).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_tmdb_title(
    State(state): State<Arc<AppState>>,
    Path((kind, id)): Path<(String, u64)>,
) -> Response {
    let Some(key) = resolve_tmdb_key(&state).await else {
        return json_err(StatusCode::PRECONDITION_REQUIRED, "尚未配置 TMDB API Key");
    };
    match state.tmdb.fetch_title_detail(&key, &kind, id).await {
        Ok(detail) => Json(detail).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_tmdb_person(
    State(state): State<Arc<AppState>>,
    Path(id): Path<u64>,
) -> Response {
    let Some(key) = resolve_tmdb_key(&state).await else {
        return json_err(StatusCode::PRECONDITION_REQUIRED, "尚未配置 TMDB API Key");
    };
    match state.tmdb.fetch_person_detail(&key, id).await {
        Ok(detail) => Json(detail).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}
