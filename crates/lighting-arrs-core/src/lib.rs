pub mod api_keys;
pub mod arr_bridge;
pub mod autostart;
pub mod bootstrapper;
pub mod disk_space;
pub mod download_engine;
pub mod net_tuner;
pub mod single_instance;
pub mod state;
pub mod supervisor;
pub mod tracker_probe;

pub use arr_bridge::{
    compare_releases_v2, fetch_qb_snapshot, grab_release_to_backend, grab_release_to_qb,
    qb_add_torrent_bytes, qb_add_url, qb_delete, qb_set_paused, resolve_grab_source,
    score_lg_c5_release, search_prowlarr, search_prowlarr_with_options, DownloadDeckSnapshot,
    DownloadTask, EngineHealthSummary, HealthCheckItem, PeerBreakdown, ReleaseSpecBadges,
    SearchCategory, SearchRelease, TorrentDetailSnapshot, TorrentFileItem, TorrentPeerItem,
};
pub use autostart::{cleanup_legacy_autostart, is_autostart_enabled, set_autostart_enabled};
pub use bootstrapper::{
    ensure_qb_ini_initialized, render_qbittorrent_ini, run_bootstrap_install, BootstrapManager,
    BootstrapPhase, BootstrapStatus,
};
pub use disk_space::{
    probe_disk_volume, probe_media_disk_space, DiskSpaceSummary, DiskVolumeInfo,
    DISK_CRITICAL_BYTES, DISK_LOW_BYTES,
};
pub use download_engine::embedded_rqbit::EmbeddedRqbitBackend;
pub use download_engine::importer::{
    import_completed_download, move_entry_with_cross_device_fallback,
    notify_jellyfin_library_refresh, MetaStore, TaskMeta,
};
pub use download_engine::qbittorrent::{
    apply_posix_disk_io_fix, qbittorrent_ini_path, read_qb_bound_interface, sync_qb_categories,
    sync_qb_interface, sync_qb_upload_limit, QbittorrentBackend,
};
pub use download_engine::{
    create_download_engine, AddSource, DownloadBackend, DownloadBackendManager, DownloadEngine,
    DownloadEngineKind, EngineLogSink, ServiceLaunchSpec,
};
pub use net_tuner::{
    apply_qb_live_upload_limit, audit_network_state, bind_qb_to_interface, is_virtual_adapter,
    list_network_adapters, recommend_physical_nic, resolve_target_adapter, NetworkAdapterInfo,
    NetworkAuditSnapshot,
};
pub use single_instance::{SingleInstance, SingleInstanceGuard, SingleInstanceResult};
pub use state::{
    discover_install_dir, has_minimized_flag, parse_cli_install_dir, read_install_dir_pointer,
    save_install_dir_pointer, ConfigError, LightingConfig, LogLine, LogStream, ServiceId,
    ServicePorts, ServiceState, ServiceStatus, StackSnapshot,
};
pub use supervisor::{probe_tcp_port, CrashTracker, RingBuffer, Supervisor, SupervisorSink};
pub use tracker_probe::{
    classify_cn_ipv6, decode_info_hash_hex, probe_releases_health, ReleaseProbeResult,
    SearchProbeResponse,
};
