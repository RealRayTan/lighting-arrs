//! LightingArrs — Ultra-lightweight pure-Rust Win32 tray daemon + embedded cinema WebUI.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod server;
mod tmdb;
mod tray_win32;

use std::net::SocketAddr;
use std::sync::Arc;

use lighting_arrs_core::{
    discover_install_dir, has_minimized_flag, is_autostart_enabled, parse_cli_install_dir,
    save_install_dir_pointer, set_autostart_enabled, BootstrapManager, DownloadBackendManager,
    DownloadEngineKind, LightingConfig, LogLine, ServiceId, ServiceStatus, SingleInstance,
    SingleInstanceResult, Supervisor, SupervisorSink,
};
use tokio::sync::{Notify, RwLock};
use tracing::{error, info, warn};

use crate::server::{build_router, spawn_idle_watchdog, AppState};
use crate::tmdb::TmdbClient;
use crate::tray_win32::{TrayCommand, TrayHandle};

struct TraySupervisorSink {
    tray: Arc<TrayHandle>,
}

impl SupervisorSink for TraySupervisorSink {
    fn on_state_changed(&self, _status: ServiceStatus, all_statuses: Vec<ServiceStatus>) {
        self.tray.update_statuses(all_statuses);
    }
    fn on_log_batch(&self, _lines: Vec<LogLine>) {}
    fn on_crash_alert(&self, id: ServiceId, exit_code: Option<u32>) {
        warn!(service = ?id, exit_code = ?exit_code, "engine process crashed");
    }
}

fn open_browser_url(url: &str) {
    if let Err(e) = open::that(url) {
        warn!(url, error = %e, "failed to open browser");
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let args: Vec<String> = std::env::args().collect();
    let cli_install_dir = parse_cli_install_dir(&args);
    let start_minimized = has_minimized_flag(&args);

    // 1. Single-instance Win32 Mutex + Named Pipe wakeup
    let mut guard = match SingleInstance::acquire() {
        Ok(SingleInstanceResult::Primary(g)) => g,
        Ok(SingleInstanceResult::AlreadyRunning) => {
            info!("another LightingArrs instance is running; opened its WebUI and exiting");
            return;
        }
        Err(err) => {
            error!(error = %err, "single-instance acquisition failed");
            return;
        }
    };

    // 2. Discover portable directory and load lighting-arrs.json
    let config =
        discover_install_dir(cli_install_dir).and_then(
            |dir| match LightingConfig::from_install_dir(&dir) {
                Ok(cfg) => {
                    let _ = save_install_dir_pointer(&dir);
                    Some(cfg)
                }
                Err(e) => {
                    warn!(error = %e, "failed to load lighting-arrs config");
                    None
                }
            },
        );

    let ui_port = config.as_ref().map(|c| c.ui_port).unwrap_or(7860);

    // 3. Spawn dedicated 0%-CPU Win32 system tray
    let initial_autostart = is_autostart_enabled();
    let (tray_raw, mut tray_rx) = match TrayHandle::spawn(initial_autostart) {
        Ok(pair) => pair,
        Err(err) => {
            error!(error = %err, "failed to initialize Win32 tray");
            return;
        }
    };
    let tray = Arc::new(tray_raw);

    // 4. Initialize Job Object + IOCP supervisor (starts in deep sleep: 0 background engines)
    let sink: Arc<dyn SupervisorSink> = Arc::new(TraySupervisorSink { tray: tray.clone() });
    let supervisor = match Supervisor::new(config, sink) {
        Ok(sup) => sup,
        Err(err) => {
            error!(error = %err, "failed to initialize supervisor");
            tray.shutdown();
            return;
        }
    };

    tray.update_statuses(supervisor.all_statuses().await);

    // 5. Bind embedded local HTTP server (auto-fallback if preferred port is busy)
    let mut bound_port = ui_port;
    let listener = loop {
        let addr = SocketAddr::from(([127, 0, 0, 1], bound_port));
        match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => break l,
            Err(_) if bound_port < ui_port.saturating_add(20) => {
                bound_port += 1;
            }
            Err(e) => {
                error!(error = %e, "failed to bind local HTTP port");
                tray.shutdown();
                return;
            }
        }
    };

    let ui_url = format!("http://127.0.0.1:{bound_port}");
    info!(url = %ui_url, "LightingArrs local cinema server listening");

    let download_backend = Arc::new(DownloadBackendManager::new(
        supervisor.http_client().clone(),
    ));
    {
        let sup_for_logs = Arc::clone(&supervisor);
        let rt_handle = tokio::runtime::Handle::current();
        download_backend
            .set_log_sink(Arc::new(move |stream, line| {
                let sup = Arc::clone(&sup_for_logs);
                rt_handle.spawn(async move {
                    sup.push_external_log(ServiceId::Qbittorrent, stream, line)
                        .await;
                });
            }))
            .await;
    }

    let state = Arc::new(AppState {
        supervisor: supervisor.clone(),
        download_backend: download_backend.clone(),
        tmdb: Arc::new(TmdbClient::new()),
        bootstrap: Arc::new(BootstrapManager::new()),
        tray: Some(tray.clone()),
        last_prowlarr_use: RwLock::new(None),
        last_qb_busy: RwLock::new(None),
    });

    spawn_idle_watchdog(state.clone());

    let shutdown_signal = Arc::new(Notify::new());
    let router = build_router(state.clone());
    let server_shutdown = shutdown_signal.clone();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                server_shutdown.notified().await;
            })
            .await;
    });

    // Listen for second-instance SHOW wakeups
    if let Some(mut show_rx) = guard.start_listener() {
        let url_clone = ui_url.clone();
        tokio::spawn(async move {
            while show_rx.recv().await.is_some() {
                open_browser_url(&url_clone);
            }
        });
    }

    if !start_minimized {
        open_browser_url(&ui_url);
    }

    // 6. Handle tray menu commands + Ctrl+C until exit
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("received Ctrl+C; shutting down");
                break;
            }
            maybe_cmd = tray_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    break;
                };
                match cmd {
                    TrayCommand::OpenUi => open_browser_url(&ui_url),
                    TrayCommand::StartAll => {
                        state.touch_prowlarr().await;
                        state.touch_qb().await;
                        let sup = supervisor.clone();
                        let backend = download_backend.clone();
                        tokio::spawn(async move {
                            let _ = sup.start_all().await;
                            if let Some(cfg) = sup.get_config().await {
                                if cfg.download_engine == DownloadEngineKind::EmbeddedRqbit {
                                    let _ = backend.wake(&cfg).await;
                                }
                            }
                        });
                    }
                    TrayCommand::StopAll => {
                        let sup = supervisor.clone();
                        let backend = download_backend.clone();
                        tokio::spawn(async move {
                            let _ = sup.stop_all().await;
                            let _ = backend.stop_embedded().await;
                        });
                    }
                    TrayCommand::OpenWebUi(target) => {
                        if target == "media" {
                            let (_, _, media_url) = supervisor.probe_media_server().await;
                            open_browser_url(&media_url);
                        } else if let Some(cfg) = supervisor.get_config().await {
                            let url = if let Some(id) = ServiceId::from_target_str(&target) {
                                cfg.webui_url(id)
                            } else {
                                ui_url.clone()
                            };
                            open_browser_url(&url);
                        }
                    }
                    TrayCommand::OpenInstallDir => {
                        if let Some(cfg) = supervisor.get_config().await {
                            let _ = open::that(&cfg.install_dir);
                        }
                    }
                    TrayCommand::ToggleAutostart => {
                        let next = !is_autostart_enabled();
                        if let Ok(actual) = set_autostart_enabled(next) {
                            tray.sync_autostart(actual);
                        }
                    }
                    TrayCommand::QuitApp => {
                        info!("tray requested QuitApp");
                        break;
                    }
                }
            }
        }
    }

    // Graceful shutdown sequence
    let _ = download_backend.stop_embedded().await;
    let _ = supervisor.stop_all().await;
    shutdown_signal.notify_waiters();
    let _ = server_handle.await;
    guard.shutdown();
    tray.shutdown();
}
