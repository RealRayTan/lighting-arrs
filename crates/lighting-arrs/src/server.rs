//! Embedded single-binary HTTP server (`axum`) serving the cinema WebUI + JSON/SSE APIs
//! with on-demand engine cold wake, automatic idle sleep, bootstrapper, and NIC tuning.

use std::collections::HashMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, StreamExt};
use lighting_arrs_core::{
    audit_network_state, grab_release_to_backend, is_autostart_enabled, probe_media_disk_space,
    probe_releases_health, qbittorrent_ini_path, resolve_target_adapter, run_bootstrap_install,
    save_install_dir_pointer, search_prowlarr_with_options, set_autostart_enabled,
    sync_qb_categories, sync_qb_upload_limit, BootstrapManager, DownloadBackendManager,
    DownloadEngineKind, LightingConfig, SearchCategory, ServiceId, ServiceState, StackSnapshot,
    Supervisor,
};
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::RwLock;
use tracing::info;

use crate::tmdb::{HomeDiscoverPayload, TmdbClient};
use crate::tray_win32::TrayHandle;

const INDEX_HTML_GZ: &[u8] = include_bytes!("../web-dist/index.html.gz");
const APP_CSS_GZ: &[u8] = include_bytes!("../web-dist/app.css.gz");
const APP_JS_GZ: &[u8] = include_bytes!("../web-dist/app.js.gz");
const ICON_PNG: &[u8] = include_bytes!("../assets/icons/icon-256.png");

pub struct AppState {
    pub supervisor: Arc<Supervisor>,
    pub download_backend: Arc<DownloadBackendManager>,
    pub tmdb: Arc<TmdbClient>,
    pub bootstrap: Arc<BootstrapManager>,
    pub tray: Option<Arc<TrayHandle>>,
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
        .route("/api/logs/{target}/clear", post(api_clear_logs))
        .route("/api/logs/{target}/stream", get(api_logs_stream))
        .route("/api/bootstrap/status", get(api_bootstrap_status))
        .route("/api/bootstrap/install", post(api_bootstrap_install))
        .route("/api/network/adapters", get(api_network_adapters))
        .route("/api/network/bind-qb", post(api_network_bind_qb))
        .route("/api/search", get(api_search))
        .route("/api/search/probe", post(api_search_probe))
        .route("/api/qb/snapshot", get(api_qb_snapshot))
        .route(
            "/api/qb/torrent/{hash}/details",
            get(api_qb_torrent_details),
        )
        .route("/api/qb/torrent/{hash}/files", post(api_qb_torrent_files))
        .route("/api/qb/grab", post(api_qb_grab))
        .route("/api/qb/pause", post(api_qb_pause))
        .route("/api/qb/delete", post(api_qb_delete))
        .route("/api/tmdb/home", get(api_tmdb_home))
        .route("/api/tmdb/brand/{brand}", get(api_tmdb_brand))
        .route("/api/tmdb/search", get(api_tmdb_search))
        .route("/api/tmdb/title/{kind}/{id}", get(api_tmdb_title))
        .route("/api/tmdb/person/{id}", get(api_tmdb_person))
        .route("/api/tmdb/img/{size}/{file}", get(api_tmdb_img))
        .with_state(state)
}

/// Background idle sleep watchdog: gracefully sleeps Prowlarr and qBittorrent when idle,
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
                        "Prowlarr idle threshold reached; entering auto-sleep"
                    );
                    let _ = state.supervisor.sleep_service(ServiceId::Prowlarr).await;
                }
            }

            // 2. Download engine idle check (only sleep when 0 active/unpaused torrents)
            let dl_running = match cfg.download_engine {
                DownloadEngineKind::EmbeddedRqbit => matches!(
                    state.download_backend.embedded_runtime_state().await,
                    ServiceState::Running
                ),
                DownloadEngineKind::Qbittorrent => statuses.iter().any(|s| {
                    s.id == ServiceId::Qbittorrent && matches!(s.state, ServiceState::Running)
                }),
            };
            if dl_running {
                let snap = state.download_backend.snapshot(&cfg).await;
                let has_active = snap.tasks.iter().any(|t| {
                    !t.paused && (t.progress < 0.9999 || t.dlspeed_bps > 0 || t.upspeed_bps > 0)
                });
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
                            engine = ?cfg.download_engine,
                            "Download engine has 0 active tasks past threshold; entering auto-sleep"
                        );
                        match cfg.download_engine {
                            DownloadEngineKind::EmbeddedRqbit => {
                                let _ = state.download_backend.sleep(&cfg).await;
                            }
                            DownloadEngineKind::Qbittorrent => {
                                let _ =
                                    state.supervisor.sleep_service(ServiceId::Qbittorrent).await;
                            }
                        }
                    }
                }
            }
        }
    });
}

async fn serve_index() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CONTENT_ENCODING, "gzip"),
            (header::VARY, "Accept-Encoding"),
            (header::CACHE_CONTROL, "no-cache, no-store, must-revalidate"),
        ],
        INDEX_HTML_GZ,
    )
        .into_response()
}

async fn serve_css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CONTENT_ENCODING, "gzip"),
            (header::VARY, "Accept-Encoding"),
            (header::CACHE_CONTROL, "no-cache, no-store, must-revalidate"),
        ],
        APP_CSS_GZ,
    )
        .into_response()
}

async fn serve_js() -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CONTENT_ENCODING, "gzip"),
            (header::VARY, "Accept-Encoding"),
            (header::CACHE_CONTROL, "no-cache, no-store, must-revalidate"),
        ],
        APP_JS_GZ,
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
    let download_engine = cfg.as_ref().map(|c| c.download_engine).unwrap_or_default();
    let mut services = state.supervisor.all_statuses().await;
    if download_engine == DownloadEngineKind::EmbeddedRqbit {
        let embedded_state = state.download_backend.embedded_runtime_state().await;
        for svc in &mut services {
            if svc.id == ServiceId::Qbittorrent {
                svc.state = embedded_state.clone();
                svc.pid = None;
                svc.port = 0;
                svc.webui_url.clear();
            }
        }
    }
    let warnings = state.supervisor.preflight_warnings().await;
    let (media_server_name, media_server_online, media_server_url) =
        state.supervisor.probe_media_server().await;
    let net_audit = audit_network_state(cfg.as_ref());
    let active_nic = if download_engine == DownloadEngineKind::EmbeddedRqbit {
        net_audit
            .bound_interface
            .or(state.download_backend.embedded_active_nic().await)
    } else {
        net_audit.bound_interface
    };

    let snap = StackSnapshot {
        install_dir: cfg.as_ref().map(|c| c.install_dir.display().to_string()),
        install_dir_valid: cfg
            .as_ref()
            .map(|c| c.is_valid_install_layout())
            .unwrap_or(false),
        prowlarr_installed: cfg
            .as_ref()
            .map(|c| c.is_prowlarr_installed())
            .unwrap_or(false),
        qb_installed: cfg.as_ref().map(|c| c.is_qb_installed()).unwrap_or(false),
        qb_ini_ready: cfg
            .as_ref()
            .map(|c| qbittorrent_ini_path(c).is_file())
            .unwrap_or(false),
        qb_bound_nic: active_nic,
        recommended_nic: net_audit.recommended_interface,
        config_version: cfg.as_ref().map(|c| c.version.clone()),
        autostart_enabled: is_autostart_enabled(),
        media_server_name,
        media_server_online,
        media_server_url,
        ui_port: cfg.as_ref().map(|c| c.ui_port).unwrap_or(7860),
        idle_sleep_mins: cfg.as_ref().map(|c| c.idle_sleep_mins).unwrap_or(15),
        has_tmdb_key: cfg.as_ref().and_then(|c| c.resolved_tmdb_key()).is_some(),
        has_jellyfin_key: cfg
            .as_ref()
            .map(|c| !c.jellyfin_api_key.trim().is_empty())
            .unwrap_or(false),
        download_engine,
        movies_dir: cfg
            .as_ref()
            .map(|c| c.movies_dir.display().to_string())
            .unwrap_or_default(),
        tv_dir: cfg
            .as_ref()
            .map(|c| c.tv_dir.display().to_string())
            .unwrap_or_default(),
        upload_limit_kb: cfg.as_ref().map(|c| c.upload_limit_kb).unwrap_or(500),
        disk: cfg
            .as_ref()
            .map(|c| probe_media_disk_space(&c.movies_dir, &c.tv_dir))
            .unwrap_or_default(),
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
    jellyfin_api_key: Option<String>,
    download_engine: Option<DownloadEngineKind>,
    idle_sleep_mins: Option<u64>,
    #[serde(rename = "uploadLimitKB", alias = "uploadLimitKb")]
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
                .unwrap_or_else(|| PathBuf::from(r"D:\LightingArrs"));
            if !dir.is_dir() {
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    return json_err(
                        StatusCode::BAD_REQUEST,
                        format!("无法创建安装目录 {}: {e}", dir.display()),
                    );
                }
            }
            match LightingConfig::from_install_dir(&dir) {
                Ok(c) => c,
                Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
            }
        }
    };

    let previous_engine = cfg.download_engine;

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
    if let Some(jk) = payload.jellyfin_api_key {
        let trimmed = jk.trim();
        if trimmed == "__CLEAR__" {
            cfg.jellyfin_api_key.clear();
        } else if !trimmed.is_empty() {
            cfg.jellyfin_api_key = trimmed.to_string();
        }
    }
    if let Some(engine) = payload.download_engine {
        cfg.download_engine = engine;
    }
    if let Some(mins) = payload.idle_sleep_mins {
        cfg.idle_sleep_mins = mins.min(240);
    }
    if let Some(ul) = payload.upload_limit_kb {
        cfg.upload_limit_kb = ul;
    }

    if let Err(e) = cfg.save() {
        return json_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("保存配置失败: {e}"),
        );
    }
    let _ = save_install_dir_pointer(&cfg.install_dir);

    // Gracefully sleep previous engine when switching backend
    if previous_engine != cfg.download_engine {
        match previous_engine {
            DownloadEngineKind::EmbeddedRqbit => {
                let _ = state.download_backend.stop_embedded().await;
            }
            DownloadEngineKind::Qbittorrent => {
                let _ = state.supervisor.sleep_service(ServiceId::Qbittorrent).await;
            }
        }
    }

    if cfg.download_engine == DownloadEngineKind::Qbittorrent {
        let _ = sync_qb_categories(&cfg);
        let _ = sync_qb_upload_limit(&cfg);
    }
    let _ = state.download_backend.apply_upload_limit(&cfg).await;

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
            if let Some(ref tray) = state.tray {
                tray.sync_autostart(actual);
            }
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
    let cfg_opt = state.supervisor.get_config().await;
    let use_embedded = cfg_opt
        .as_ref()
        .map(|c| c.download_engine == DownloadEngineKind::EmbeddedRqbit)
        .unwrap_or(true);

    let res = if target.eq_ignore_ascii_case("all") {
        match action.as_str() {
            "start" => {
                state.touch_prowlarr().await;
                state.touch_qb().await;
                let mut errs = Vec::new();
                if let Err(e) = state.supervisor.start_all().await {
                    errs.push(e);
                }
                if use_embedded {
                    if let Some(ref cfg) = cfg_opt {
                        if let Err(e) = state.download_backend.wake(cfg).await {
                            errs.push(e);
                        }
                    }
                }
                if errs.is_empty() {
                    Ok(())
                } else {
                    Err(errs.join("; "))
                }
            }
            "stop" => {
                let mut errs = Vec::new();
                if let Err(e) = state.supervisor.stop_all().await {
                    errs.push(e);
                }
                if use_embedded {
                    if let Err(e) = state.download_backend.stop_embedded().await {
                        errs.push(e);
                    }
                }
                if errs.is_empty() {
                    Ok(())
                } else {
                    Err(errs.join("; "))
                }
            }
            "restart" => {
                state.touch_prowlarr().await;
                state.touch_qb().await;
                let mut errs = Vec::new();
                if let Err(e) = state.supervisor.restart_all().await {
                    errs.push(e);
                }
                if use_embedded {
                    if let Some(ref cfg) = cfg_opt {
                        if let Err(e) = state.download_backend.restart_embedded(cfg).await {
                            errs.push(e);
                        }
                    }
                }
                if errs.is_empty() {
                    Ok(())
                } else {
                    Err(errs.join("; "))
                }
            }
            _ => Err(format!("未知动作: {action}")),
        }
    } else if let Some(id) = ServiceId::from_target_str(&target) {
        if id == ServiceId::Qbittorrent && use_embedded {
            match (action.as_str(), cfg_opt.as_ref()) {
                ("start" | "wake", Some(cfg)) => {
                    state.touch_qb().await;
                    state.download_backend.wake(cfg).await
                }
                ("sleep", Some(cfg)) => state.download_backend.sleep(cfg).await,
                ("stop", _) => state.download_backend.stop_embedded().await,
                ("restart", Some(cfg)) => {
                    state.touch_qb().await;
                    state.download_backend.restart_embedded(cfg).await
                }
                (_, None) => Err("尚未配置安装目录".to_string()),
                _ => Err(format!("未知动作: {action}")),
            }
        } else {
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
                "sleep" => state.supervisor.sleep_service(id).await,
                "restart" => {
                    match id {
                        ServiceId::Prowlarr => state.touch_prowlarr().await,
                        ServiceId::Qbittorrent => state.touch_qb().await,
                    }
                    state.supervisor.restart_service(id).await
                }
                _ => Err(format!("未知动作: {action}")),
            }
        }
    } else {
        Err(format!("未知引擎: {target}"))
    };

    match res {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_logs(State(state): State<Arc<AppState>>, Path(target): Path<String>) -> Response {
    let Some(id) = ServiceId::from_target_str(&target) else {
        return json_err(StatusCode::BAD_REQUEST, format!("未知引擎: {target}"));
    };
    let lines = state.supervisor.get_logs(id, 200).await;
    Json(lines).into_response()
}

async fn api_clear_logs(
    State(state): State<Arc<AppState>>,
    Path(target): Path<String>,
) -> Response {
    let Some(id) = ServiceId::from_target_str(&target) else {
        return json_err(StatusCode::BAD_REQUEST, format!("未知引擎: {target}"));
    };
    state.supervisor.clear_logs(id).await;
    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn api_logs_stream(
    State(state): State<Arc<AppState>>,
    Path(target): Path<String>,
) -> Response {
    let Some(id) = ServiceId::from_target_str(&target) else {
        return json_err(StatusCode::BAD_REQUEST, format!("未知引擎: {target}"));
    };

    let history = state.supervisor.get_logs(id, 100).await;
    let rx = state.supervisor.subscribe_logs();

    let history_stream = stream::iter(history.into_iter().filter_map(|line| {
        serde_json::to_string(&line)
            .ok()
            .map(|json| Ok::<Event, Infallible>(Event::default().data(json)))
    }));

    let live_stream = stream::unfold(rx, move |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(line) => {
                    if line.service == id {
                        if let Ok(json) = serde_json::to_string(&line) {
                            return Some((
                                Ok::<Event, Infallible>(Event::default().data(json)),
                                rx,
                            ));
                        }
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return None,
            }
        }
    });

    Sse::new(history_stream.chain(live_stream))
        .keep_alive(KeepAlive::default())
        .into_response()
}

async fn api_bootstrap_status(State(state): State<Arc<AppState>>) -> Response {
    let snap = state.bootstrap.snapshot().await;
    Json(snap).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BootstrapInstallPayload {
    install_dir: Option<String>,
    #[serde(default = "default_true")]
    prowlarr: bool,
    #[serde(default = "default_true")]
    qbittorrent: bool,
}

fn default_true() -> bool {
    true
}

async fn api_bootstrap_install(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BootstrapInstallPayload>,
) -> Response {
    let target_dir = payload
        .install_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let cfg = match (target_dir, state.supervisor.get_config().await) {
        (Some(dir), existing) => {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return json_err(
                    StatusCode::BAD_REQUEST,
                    format!("无法创建部署目录 {}: {e}", dir.display()),
                );
            }
            let mut next = LightingConfig::from_install_dir(&dir)
                .unwrap_or_else(|_| LightingConfig::default_for_dir(dir.clone()));
            if let Some(old) = existing {
                if next.tmdb_api_key.is_empty() {
                    next.tmdb_api_key = old.tmdb_api_key;
                }
                if next.movies_dir.as_os_str().is_empty() {
                    next.movies_dir = old.movies_dir;
                }
                if next.tv_dir.as_os_str().is_empty() {
                    next.tv_dir = old.tv_dir;
                }
            }
            let _ = next.save();
            let _ = save_install_dir_pointer(&next.install_dir);
            state.supervisor.set_config(next.clone()).await;
            next
        }
        (None, Some(existing)) => existing,
        (None, None) => {
            let dir = PathBuf::from(r"D:\LightingArrs");
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return json_err(
                    StatusCode::BAD_REQUEST,
                    format!("无法创建默认部署目录 {}: {e}", dir.display()),
                );
            }
            let cfg = LightingConfig::default_for_dir(dir);
            let _ = cfg.save();
            let _ = save_install_dir_pointer(&cfg.install_dir);
            state.supervisor.set_config(cfg.clone()).await;
            cfg
        }
    };

    if let Err(e) = state.bootstrap.try_begin("开始部署便携引擎").await {
        return json_err(StatusCode::CONFLICT, e);
    }

    let manager = state.bootstrap.clone();
    tokio::spawn(async move {
        run_bootstrap_install(manager, cfg, payload.prowlarr, payload.qbittorrent).await;
    });

    Json(serde_json::json!({ "ok": true, "started": true })).into_response()
}

async fn api_network_adapters(State(state): State<Arc<AppState>>) -> Response {
    let cfg = state.supervisor.get_config().await;
    let audit = audit_network_state(cfg.as_ref());
    Json(audit).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BindNicPayload {
    interface: Option<String>,
}

async fn api_network_bind_qb(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BindNicPayload>,
) -> Response {
    let Some(mut cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };
    let target = match resolve_target_adapter(payload.interface.as_deref()) {
        Ok(a) => a,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e),
    };

    cfg.bound_nic = Some(target.friendly_name.clone());
    if let Err(e) = cfg.save() {
        return json_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("保存物理网卡配置失败: {e}"),
        );
    }
    state.supervisor.set_config(cfg.clone()).await;

    match state.download_backend.bind_interface(&cfg, &target).await {
        Ok(msg) => Json(serde_json::json!({ "ok": true, "message": msg })).into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e),
    }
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
    let force_refresh = params
        .get("refresh")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let Some(cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };

    // On-demand cold wake Prowlarr if sleeping/stopped
    state.touch_prowlarr().await;
    if let Err(e) = state.supervisor.ensure_running(ServiceId::Prowlarr).await {
        return json_err(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("唤醒 Prowlarr 失败: {e}"),
        );
    }

    match search_prowlarr_with_options(
        state.supervisor.http_client(),
        &cfg,
        query,
        cat,
        force_refresh,
    )
    .await
    {
        Ok(items) => {
            state.touch_prowlarr().await;
            Json(items).into_response()
        }
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchProbePayload {
    #[serde(default)]
    hashes: Vec<String>,
    #[serde(default)]
    peer_probe_hashes: Vec<String>,
}

async fn api_search_probe(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SearchProbePayload>,
) -> Response {
    let cfg = state.supervisor.get_config().await;
    let res =
        probe_releases_health(cfg.as_ref(), &payload.hashes, &payload.peer_probe_hashes).await;
    Json(res).into_response()
}

async fn api_qb_snapshot(State(state): State<Arc<AppState>>) -> Response {
    let Some(cfg) = state.supervisor.get_config().await else {
        return Json(lighting_arrs_core::DownloadDeckSnapshot::default()).into_response();
    };
    let snap = state.download_backend.snapshot(&cfg).await;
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

    // On-demand cold wake download engine if sleeping/stopped
    state.touch_qb().await;
    if cfg.download_engine == DownloadEngineKind::Qbittorrent {
        if let Err(e) = state
            .supervisor
            .ensure_running(ServiceId::Qbittorrent)
            .await
        {
            return json_err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("唤醒 qBittorrent 失败: {e}"),
            );
        }
    }

    match grab_release_to_backend(
        &state.download_backend,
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
    let snap = state.download_backend.snapshot(&cfg).await;
    if !snap.online {
        return json_err(
            StatusCode::CONFLICT,
            "下载引擎当前处于休眠状态，请先点击「手动唤醒」后再控制队列。",
        );
    }
    state.touch_qb().await;
    match state
        .download_backend
        .set_paused(&cfg, &payload.hashes, payload.paused)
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
    let snap = state.download_backend.snapshot(&cfg).await;
    if !snap.online {
        return json_err(
            StatusCode::CONFLICT,
            "下载引擎当前处于休眠状态，请先唤醒下载器后再移除任务。",
        );
    }
    state.touch_qb().await;
    match state
        .download_backend
        .delete_task(&cfg, &payload.hash, payload.delete_files)
        .await
    {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_qb_torrent_details(
    State(state): State<Arc<AppState>>,
    Path(hash): Path<String>,
) -> Response {
    let Some(cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };
    match state.download_backend.torrent_detail(&cfg, &hash).await {
        Ok(detail) => Json(detail).into_response(),
        Err(e) => json_err(StatusCode::NOT_FOUND, e),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateTorrentFilesPayload {
    only_files: Vec<usize>,
}

async fn api_qb_torrent_files(
    State(state): State<Arc<AppState>>,
    Path(hash): Path<String>,
    Json(payload): Json<UpdateTorrentFilesPayload>,
) -> Response {
    let Some(cfg) = state.supervisor.get_config().await else {
        return json_err(StatusCode::BAD_REQUEST, "尚未配置安装目录");
    };
    state.touch_qb().await;
    match state
        .download_backend
        .update_torrent_files(&cfg, &hash, payload.only_files)
        .await
    {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e),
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

async fn api_tmdb_brand(State(state): State<Arc<AppState>>, Path(brand): Path<String>) -> Response {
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

async fn api_tmdb_person(State(state): State<Arc<AppState>>, Path(id): Path<u64>) -> Response {
    let Some(key) = resolve_tmdb_key(&state).await else {
        return json_err(StatusCode::PRECONDITION_REQUIRED, "尚未配置 TMDB API Key");
    };
    match state.tmdb.fetch_person_detail(&key, id).await {
        Ok(detail) => Json(detail).into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_tmdb_img(
    State(state): State<Arc<AppState>>,
    Path((size, file)): Path<(String, String)>,
) -> Response {
    match state.tmdb.fetch_image(&size, &file).await {
        Ok((bytes, content_type)) => (
            [
                (header::CONTENT_TYPE, content_type),
                (
                    header::CACHE_CONTROL,
                    "public, max-age=604800, immutable".to_string(),
                ),
                (header::ETAG, format!("\"{size}-{file}\"")),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => json_err(StatusCode::BAD_GATEWAY, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lighting_arrs_core::supervisor::NoopSink;
    use tokio::net::TcpListener;

    async fn spawn_test_server(
        cfg: Option<LightingConfig>,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let supervisor = Supervisor::new(cfg, Arc::new(NoopSink)).unwrap();
        let download_backend = Arc::new(DownloadBackendManager::new(
            supervisor.http_client().clone(),
        ));
        let state = Arc::new(AppState {
            supervisor,
            download_backend,
            tmdb: Arc::new(TmdbClient::new()),
            bootstrap: Arc::new(BootstrapManager::new()),
            tray: None,
            last_prowlarr_use: RwLock::new(None),
            last_qb_busy: RwLock::new(None),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let router = build_router(state);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    #[tokio::test]
    async fn api_status_settings_and_logs_routes_work_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = LightingConfig::default_for_dir(dir.path().to_path_buf());
        let (base, handle) = spawn_test_server(Some(cfg.clone())).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        // 0. Static assets must send Cache-Control: no-cache so UI updates take effect immediately
        for path in ["/", "/app.js", "/app.css"] {
            let asset_resp = client.get(format!("{base}{path}")).send().await.unwrap();
            assert!(asset_resp.status().is_success(), "static {path} failed");
            let cc = asset_resp
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                cc.contains("no-cache"),
                "expected no-cache on {path}, got {cc:?}"
            );
        }

        // 1. GET /api/status
        let status_json: serde_json::Value = client
            .get(format!("{base}/api/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status_json["prowlarrInstalled"], false);
        assert_eq!(status_json["qbInstalled"], false);
        assert_eq!(status_json["downloadEngine"], "embeddedRqbit");
        assert_eq!(status_json["hasJellyfinKey"], false);
        assert_eq!(status_json["uploadLimitKB"], 2048);

        // 2. POST /api/settings persists Jellyfin key and supports switching to qbittorrent
        let save_resp = client
            .post(format!("{base}/api/settings"))
            .json(&serde_json::json!({
                "moviesDir": "E:\\Movies",
                "tvDir": "E:\\TV",
                "jellyfinApiKey": "jf-test-key",
                "downloadEngine": "qbittorrent",
                "uploadLimitKB": 750,
                "idleSleepMins": 20
            }))
            .send()
            .await
            .unwrap();
        assert!(save_resp.status().is_success());

        let ini_raw = std::fs::read_to_string(qbittorrent_ini_path(&cfg)).unwrap();
        assert!(ini_raw.contains("Session\\GlobalMaxUploadRate=768000"));

        let updated_status: serde_json::Value = client
            .get(format!("{base}/api/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(updated_status["downloadEngine"], "qbittorrent");
        assert_eq!(updated_status["hasJellyfinKey"], true);

        // 3. POST /api/logs/prowlarr/clear & unknown target 400
        let clr = client
            .post(format!("{base}/api/logs/prowlarr/clear"))
            .send()
            .await
            .unwrap();
        assert!(clr.status().is_success());

        let bad = client
            .post(format!("{base}/api/logs/unknown/clear"))
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

        // 4. GET /api/network/adapters & /api/bootstrap/status
        let net_resp = client
            .get(format!("{base}/api/network/adapters"))
            .send()
            .await
            .unwrap();
        assert!(net_resp.status().is_success());

        let boot_resp: serde_json::Value = client
            .get(format!("{base}/api/bootstrap/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(boot_resp["phase"], "idle");

        handle.abort();
    }

    #[tokio::test]
    async fn search_prowlarr_caches_queries_honors_refresh_and_keeps_dirty_tv_tagged_4k_remux() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let mock_router = Router::new().route(
            "/api/v1/search",
            get(move || {
                let c = hits_clone.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!([
                        {
                            "guid": "knaben-odyssey-remux",
                            "title": "The.Odyssey.2026.2160p.Hybrid.UHD.BluRay.REMUX.DV.HDR10+.MULTi.DTS.MA.H265-BTM",
                            "indexer": "Knaben",
                            "size": 97925254348u64,
                            "seeders": 662,
                            "categories": [{ "id": 5000, "name": "TV" }]
                        }
                    ]))
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_port = listener.local_addr().unwrap().port();
        let mock_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, mock_router).await;
        });

        let dir = tempfile::tempdir().unwrap();
        let prowlarr_cfg_dir = dir.path().join("config").join("prowlarr");
        std::fs::create_dir_all(&prowlarr_cfg_dir).unwrap();
        std::fs::write(
            prowlarr_cfg_dir.join("config.xml"),
            "<Config><ApiKey>unit-test-key</ApiKey></Config>",
        )
        .unwrap();

        let mut cfg = LightingConfig::default_for_dir(dir.path().to_path_buf());
        cfg.ports.prowlarr = mock_port;
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let unique_query = format!("OdysseyCacheGuard {mock_port}");

        // 1st call: hits mock Prowlarr and retains 4K REMUX despite dirty TV(5000) category
        let first =
            search_prowlarr_with_options(&http, &cfg, &unique_query, SearchCategory::Movie, false)
                .await
                .unwrap();
        assert_eq!(first.len(), 1);
        assert!(first[0].title.contains("REMUX"));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // 2nd identical call: served from 5-minute in-memory cache without re-querying Prowlarr
        let second =
            search_prowlarr_with_options(&http, &cfg, &unique_query, SearchCategory::Movie, false)
                .await
                .unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // 3rd call with force_refresh=true: bypasses cache and hits Prowlarr again
        let third =
            search_prowlarr_with_options(&http, &cfg, &unique_query, SearchCategory::Movie, true)
                .await
                .unwrap();
        assert_eq!(third.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        mock_handle.abort();
    }
}
