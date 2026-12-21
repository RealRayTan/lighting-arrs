pub mod api_keys;
pub mod arr_bridge;
pub mod autostart;
pub mod download_engine;
pub mod single_instance;
pub mod state;
pub mod supervisor;

pub use arr_bridge::{
    fetch_qb_snapshot, grab_release_to_qb, qb_add_url, qb_delete, qb_set_paused,
    score_lg_c5_release, search_prowlarr, DownloadDeckSnapshot, DownloadTask, ReleaseSpecBadges,
    SearchCategory, SearchRelease,
};
pub use autostart::{cleanup_legacy_autostart, is_autostart_enabled, set_autostart_enabled};
pub use download_engine::qbittorrent::{apply_posix_disk_io_fix, sync_qb_categories};
pub use download_engine::{
    create_download_engine, DownloadEngine, DownloadEngineKind, ServiceLaunchSpec,
};
pub use single_instance::{SingleInstance, SingleInstanceGuard, SingleInstanceResult};
pub use state::{
    discover_install_dir, has_minimized_flag, parse_cli_install_dir, read_install_dir_pointer,
    save_install_dir_pointer, ConfigError, LightingConfig, LogLine, LogStream, ServiceId,
    ServicePorts, ServiceState, ServiceStatus, StackSnapshot,
};
pub use supervisor::{
    probe_plex_online, probe_tcp_port, CrashTracker, RingBuffer, Supervisor, SupervisorSink,
};
