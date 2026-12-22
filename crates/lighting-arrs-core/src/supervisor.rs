use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::future::join_all;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, Notify, RwLock};
use tracing::{info, warn};

use crate::api_keys::read_servarr_api_key;
use crate::download_engine::qbittorrent::{apply_posix_disk_io_fix, sync_qb_doh_network_profile};
use crate::download_engine::{create_download_engine, DownloadEngineKind, ServiceLaunchSpec};
use crate::net_tuner::audit_network_state;
use crate::state::{LightingConfig, LogLine, LogStream, ServiceId, ServiceState, ServiceStatus};

const LOG_RING_CAPACITY: usize = 1000;
const GRACEFUL_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const READINESS_TIMEOUT: Duration = Duration::from_secs(20);
const READINESS_POLL_INTERVAL: Duration = Duration::from_millis(250);
const CRASH_WINDOW: Duration = Duration::from_secs(300);
const STABLE_RUN_RESET: Duration = Duration::from_secs(60);
const BACKOFF_MS: [u64; 3] = [2_000, 5_000, 15_000];
const MAX_AUTO_RESTARTS: usize = 3;

#[derive(Debug, Clone)]
pub struct RingBuffer {
    cap: usize,
    buf: VecDeque<LogLine>,
}

impl RingBuffer {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            buf: VecDeque::with_capacity(cap.min(256)),
        }
    }

    pub fn push(&mut self, line: LogLine) {
        if self.cap == 0 {
            return;
        }
        if self.buf.len() >= self.cap {
            self.buf.pop_front();
        }
        self.buf.push_back(line);
    }

    pub fn tail(&self, limit: usize) -> Vec<LogLine> {
        let count = limit.min(self.buf.len());
        let start = self.buf.len().saturating_sub(count);
        self.buf.iter().skip(start).cloned().collect()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

#[derive(Debug, Default)]
pub struct CrashTracker {
    recent_crashes: VecDeque<Instant>,
}

impl CrashTracker {
    pub fn reset(&mut self) {
        self.recent_crashes.clear();
    }

    /// Records a crash at `now`, returning `(restarts_in_window, next_retry_ms)`.
    /// If `next_retry_ms` is `None`, the service exceeded the backoff limit and stays `Crashed`.
    pub fn record_crash(&mut self, now: Instant) -> (u32, Option<u64>) {
        while let Some(&front) = self.recent_crashes.front() {
            if now.duration_since(front) > CRASH_WINDOW {
                self.recent_crashes.pop_front();
            } else {
                break;
            }
        }
        self.recent_crashes.push_back(now);
        let count = self.recent_crashes.len();
        if count <= MAX_AUTO_RESTARTS {
            (count as u32, Some(BACKOFF_MS[count - 1]))
        } else {
            (MAX_AUTO_RESTARTS as u32, None)
        }
    }
}

/// Callback interface wired by Tauri (`tray.rs` / `lib.rs`) to keep `supervisor.rs`
/// decoupled and unit-testable without a Tauri runtime.
pub trait SupervisorSink: Send + Sync {
    fn on_state_changed(&self, status: ServiceStatus, all_statuses: Vec<ServiceStatus>);
    fn on_log_batch(&self, lines: Vec<LogLine>);
    fn on_crash_alert(&self, id: ServiceId, exit_code: Option<u32>);
}

pub struct NoopSink;

impl SupervisorSink for NoopSink {
    fn on_state_changed(&self, _status: ServiceStatus, _all_statuses: Vec<ServiceStatus>) {}
    fn on_log_batch(&self, _lines: Vec<LogLine>) {}
    fn on_crash_alert(&self, _id: ServiceId, _exit_code: Option<u32>) {}
}

#[derive(Debug, Clone, Copy)]
enum IocpEvent {
    NewProcess {
        service: ServiceId,
        pid: u32,
    },
    ProcessExit {
        service: ServiceId,
        pid: u32,
        abnormal: bool,
    },
    ActiveProcessZero {
        service: ServiceId,
    },
}

struct ServiceRuntime {
    state: ServiceState,
    pid: Option<u32>,
    started_at: Option<Instant>,
    restarts: u32,
    generation: u64,
    sleep_pending: bool,
    crash_tracker: CrashTracker,
    logs: RingBuffer,
    zero_notify: Arc<Notify>,
    #[cfg(windows)]
    job: Option<win_job::ServiceJob>,
    #[cfg(windows)]
    root_handle: Option<win_job::OwnedHandle>,
}

impl ServiceRuntime {
    fn new() -> Self {
        Self {
            state: ServiceState::Stopped,
            pid: None,
            started_at: None,
            restarts: 0,
            generation: 0,
            sleep_pending: false,
            crash_tracker: CrashTracker::default(),
            logs: RingBuffer::new(LOG_RING_CAPACITY),
            zero_notify: Arc::new(Notify::new()),
            #[cfg(windows)]
            job: None,
            #[cfg(windows)]
            root_handle: None,
        }
    }
}

pub struct Supervisor {
    config: RwLock<Option<LightingConfig>>,
    services: RwLock<HashMap<ServiceId, ServiceRuntime>>,
    http: reqwest::Client,
    sink: Arc<dyn SupervisorSink>,
    log_tx: broadcast::Sender<LogLine>,
    #[cfg(windows)]
    iocp: Arc<win_job::IocpHandle>,
    #[cfg(windows)]
    spawn_mutex: Arc<StdMutex<()>>,
}

impl Supervisor {
    pub fn new(
        initial_config: Option<LightingConfig>,
        sink: Arc<dyn SupervisorSink>,
    ) -> Result<Arc<Self>, String> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

        let (log_tx, _) = broadcast::channel::<LogLine>(256);

        #[cfg(windows)]
        let iocp = Arc::new(win_job::IocpHandle::new()?);

        let mut map = HashMap::new();
        for id in ServiceId::ALL {
            let mut rt = ServiceRuntime::new();
            #[cfg(windows)]
            {
                rt.job = Some(win_job::ServiceJob::new(id, &iocp)?);
            }
            map.insert(id, rt);
        }

        let sup = Arc::new(Self {
            config: RwLock::new(initial_config),
            services: RwLock::new(map),
            http,
            sink,
            log_tx,
            #[cfg(windows)]
            iocp: iocp.clone(),
            #[cfg(windows)]
            spawn_mutex: Arc::new(StdMutex::new(())),
        });

        // Dedicated 0%-CPU blocking Win32 IOCP listener thread
        #[cfg(windows)]
        {
            let (iocp_tx, mut iocp_rx) = mpsc::unbounded_channel::<IocpEvent>();
            let iocp_for_thread = iocp;
            std::thread::Builder::new()
                .name("job-iocp".to_string())
                .spawn(move || {
                    win_job::run_iocp_loop(&iocp_for_thread, iocp_tx);
                })
                .map_err(|e| format!("Failed to spawn job-iocp thread: {e}"))?;

            let sup_weak = Arc::downgrade(&sup);
            tokio::spawn(async move {
                while let Some(ev) = iocp_rx.recv().await {
                    let Some(sup) = sup_weak.upgrade() else {
                        break;
                    };
                    sup.handle_iocp_event(ev).await;
                }
            });
        }

        Ok(sup)
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn subscribe_logs(&self) -> broadcast::Receiver<LogLine> {
        self.log_tx.subscribe()
    }

    pub async fn get_config(&self) -> Option<LightingConfig> {
        self.config.read().await.clone()
    }

    pub async fn set_config(&self, cfg: LightingConfig) {
        let mut guard = self.config.write().await;
        *guard = Some(cfg);
    }

    pub async fn preflight_warnings(&self) -> Vec<String> {
        let Some(cfg) = self.get_config().await else {
            return vec!["尚未配置 lighting-arrs 引擎目录，请先在设置中选择安装路径。".to_string()];
        };
        let mut warnings = Vec::new();
        if !cfg.is_valid_install_layout() {
            warnings.push(format!(
                "所选目录 {} 下未找到 apps\\ 子目录，可使用一键部署自动初始化。",
                cfg.install_dir.display()
            ));
        }
        let engine = create_download_engine(cfg.download_engine);
        warnings.extend(engine.preflight_warnings(&cfg));

        let net = audit_network_state(Some(&cfg));
        if cfg.is_download_engine_ready()
            && net.proxy_tun_detected
            && net.bound_interface.is_none()
            && net.recommended_interface.is_some()
        {
            if let Some(rec) = net.recommended_interface {
                let engine_name = ServiceId::Qbittorrent.display_name_for(cfg.download_engine);
                warnings.push(format!(
                    "检测到代理虚拟网卡（TUN），但{engine_name}尚未绑定物理网卡，建议一键绑定至「{rec}」避免 BT 流量误走代理。"
                ));
            }
        }

        warnings
    }

    /// Pushes an external/embedded engine log line into the SSE ring buffer and live stream.
    pub async fn push_external_log(
        &self,
        id: ServiceId,
        stream: LogStream,
        line: impl Into<String>,
    ) {
        self.push_internal_log(id, stream, line.into()).await;
    }

    pub async fn all_statuses(&self) -> Vec<ServiceStatus> {
        let cfg = self.config.read().await.clone();
        let svcs = self.services.read().await;
        ServiceId::ALL
            .iter()
            .map(|&id| build_status(id, cfg.as_ref(), svcs.get(&id)))
            .collect()
    }

    pub async fn get_logs(&self, id: ServiceId, limit: usize) -> Vec<LogLine> {
        let svcs = self.services.read().await;
        svcs.get(&id)
            .map(|rt| rt.logs.tail(limit.min(LOG_RING_CAPACITY)))
            .unwrap_or_default()
    }

    pub async fn clear_logs(&self, id: ServiceId) {
        let mut svcs = self.services.write().await;
        if let Some(rt) = svcs.get_mut(&id) {
            rt.logs.clear();
        }
    }

    /// Probes local media servers (Jellyfin primary on `:8096`, Plex fallback on `:32400`).
    /// Returns `(display_name, is_online, web_url)`.
    pub async fn probe_media_server(&self) -> (String, bool, String) {
        let (jf_port, plex_port) = {
            let guard = self.config.read().await;
            let jf = guard.as_ref().map(|c| c.ports.jellyfin).unwrap_or(8096);
            let px = guard.as_ref().map(|c| c.ports.plex).unwrap_or(32400);
            (jf, px)
        };

        let (jf_up, plex_up) = tokio::join!(
            probe_tcp_port(jf_port, Duration::from_millis(300)),
            probe_tcp_port(plex_port, Duration::from_millis(300)),
        );

        if jf_up {
            (
                "Jellyfin".to_string(),
                true,
                format!("http://127.0.0.1:{jf_port}"),
            )
        } else if plex_up {
            (
                "Plex".to_string(),
                true,
                format!("http://127.0.0.1:{plex_port}/web"),
            )
        } else {
            (
                "Jellyfin".to_string(),
                false,
                format!("http://127.0.0.1:{jf_port}"),
            )
        }
    }

    /// Ensures `id` is online and accepting local TCP connections (on-demand cold wake).
    pub async fn ensure_running(self: &Arc<Self>, id: ServiceId) -> Result<(), String> {
        let cfg = self
            .get_config()
            .await
            .ok_or_else(|| "尚未选择有效的安装目录".to_string())?;
        if id == ServiceId::Qbittorrent && cfg.download_engine == DownloadEngineKind::EmbeddedRqbit
        {
            return Ok(());
        }
        let port = cfg.port_for(id);

        if probe_tcp_port(port, Duration::from_millis(300)).await {
            return Ok(());
        }

        let already_starting = {
            let svcs = self.services.read().await;
            svcs.get(&id)
                .map(|rt| matches!(rt.state, ServiceState::Starting))
                .unwrap_or(false)
        };

        if !already_starting {
            self.start_service(id).await?;
        }

        let deadline = Instant::now() + READINESS_TIMEOUT;
        while Instant::now() < deadline {
            if probe_tcp_port(port, Duration::from_millis(300)).await {
                return Ok(());
            }
            tokio::time::sleep(READINESS_POLL_INTERVAL).await;
        }

        Err(format!(
            "{} 已启动但在 {} 秒内端口 {} 未就绪",
            id.display_name(),
            READINESS_TIMEOUT.as_secs(),
            port
        ))
    }

    pub async fn start_all(self: &Arc<Self>) -> Result<(), String> {
        let cfg = self
            .get_config()
            .await
            .ok_or_else(|| "尚未选择有效的安装目录".to_string())?;
        let mut futs = Vec::new();
        for id in ServiceId::ALL {
            if cfg.is_service_enabled(id) {
                let sup = self.clone();
                futs.push(async move { sup.start_service(id).await });
            }
        }
        let results = join_all(futs).await;
        let errors: Vec<String> = results.into_iter().filter_map(Result::err).collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    pub async fn stop_all(self: &Arc<Self>) -> Result<(), String> {
        let cfg = self.get_config().await;
        let to_stop: Vec<ServiceId> = {
            let mut svcs = self.services.write().await;
            let mut ids = Vec::new();
            for id in ServiceId::ALL {
                if let Some(rt) = svcs.get_mut(&id) {
                    if !matches!(rt.state, ServiceState::Stopped | ServiceState::Sleeping)
                        || has_active_job_procs(rt)
                    {
                        rt.generation = rt.generation.wrapping_add(1);
                        rt.sleep_pending = false;
                        rt.state = ServiceState::Stopping;
                        ids.push(id);
                    }
                }
            }
            ids
        };

        for &id in &to_stop {
            self.emit_state(id).await;
        }

        if to_stop.is_empty() {
            return Ok(());
        }

        // Phase 1: Send graceful HTTP shutdown requests in parallel
        if let Some(ref cfg) = cfg {
            let shutdown_futs = to_stop.iter().map(|&id| {
                let http = self.http.clone();
                let cfg = cfg.clone();
                async move {
                    let _ = send_graceful_http_shutdown(id, &http, &cfg).await;
                }
            });
            join_all(shutdown_futs).await;
        }

        // Phase 2: Wait up to 5s in parallel for IOCP ACTIVE_PROCESS_ZERO, then TerminateJobObject
        let wait_futs = to_stop.iter().map(|&id| {
            let sup = self.clone();
            async move { sup.await_exit_or_terminate(id, ServiceState::Stopped).await }
        });
        join_all(wait_futs).await;
        Ok(())
    }

    pub async fn restart_all(self: &Arc<Self>) -> Result<(), String> {
        self.stop_all().await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.start_all().await
    }

    pub async fn start_service(self: &Arc<Self>, id: ServiceId) -> Result<(), String> {
        let cfg = self
            .get_config()
            .await
            .ok_or_else(|| "尚未选择有效的安装目录".to_string())?;
        if id == ServiceId::Qbittorrent && cfg.download_engine == DownloadEngineKind::EmbeddedRqbit
        {
            return Ok(());
        }
        if !cfg.is_service_enabled(id) {
            return Err(format!("{} 当前已跳过或未安装", id.display_name()));
        }

        let spec = build_launch_spec(id, &cfg);
        if !spec.exe.is_file() {
            let msg = format!("未找到可执行文件: {}", spec.exe.display());
            self.push_internal_log(id, LogStream::Stderr, msg.clone())
                .await;
            return Err(msg);
        }

        let port = cfg.port_for(id);

        // Check if already running or starting under our supervision
        let generation = {
            let mut svcs = self.services.write().await;
            let rt = svcs
                .get_mut(&id)
                .ok_or_else(|| "Service runtime missing".to_string())?;
            if matches!(rt.state, ServiceState::Running | ServiceState::Starting)
                && has_active_job_procs(rt)
            {
                return Ok(());
            }
            rt.generation = rt.generation.wrapping_add(1);
            rt.sleep_pending = false;
            rt.state = ServiceState::Starting;
            rt.pid = None;
            rt.started_at = None;
            rt.generation
        };
        self.emit_state(id).await;

        // V1 Live Adoption Guard (#19): if an unmanaged V1 instance holds the port, gracefully shut it down first
        if is_local_port_open(port, Duration::from_millis(150)).await {
            self.push_internal_log(
                id,
                LogStream::Stdout,
                format!(
                    "[V2] 检测到 127.0.0.1:{port} 已有旧实例监听，先尝试 HTTP 优雅关停以接管至 Job Object..."
                ),
            )
            .await;
            let _ = send_graceful_http_shutdown(id, &self.http, &cfg).await;

            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                if !is_local_port_open(port, Duration::from_millis(120)).await {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }

            if is_local_port_open(port, Duration::from_millis(120)).await {
                let err = format!(
                    "端口 127.0.0.1:{port} 仍被外部进程占用，已中止启动 {} 以避免冲突循环。",
                    id.display_name()
                );
                self.push_internal_log(id, LogStream::Stderr, err.clone())
                    .await;
                {
                    let mut svcs = self.services.write().await;
                    if let Some(rt) = svcs.get_mut(&id) {
                        if rt.generation == generation {
                            rt.state = ServiceState::Crashed {
                                exit_code: None,
                                restarts: rt.restarts,
                                next_retry_ms: None,
                            };
                        }
                    }
                }
                self.emit_state(id).await;
                return Err(err);
            }
        }

        // Spawn inside this service's dedicated Win32 Job Object
        #[cfg(windows)]
        let (spawned_pid, stdout_read, stderr_read) = {
            let mut svcs = self.services.write().await;
            let rt = svcs
                .get_mut(&id)
                .ok_or_else(|| "Service runtime missing".to_string())?;
            if rt.generation != generation {
                return Ok(());
            }
            if rt.job.is_none() {
                rt.job = Some(win_job::ServiceJob::new(id, &self.iocp)?);
            }
            let job = rt.job.as_ref().unwrap();
            let spawn_res = win_job::spawn_in_job(&spec, job, &self.spawn_mutex);
            match spawn_res {
                Ok(sp) => {
                    let pid = sp.pid;
                    rt.pid = Some(pid);
                    rt.root_handle = Some(sp.process_handle);
                    (pid, sp.stdout_read, sp.stderr_read)
                }
                Err(e) => {
                    rt.state = ServiceState::Crashed {
                        exit_code: None,
                        restarts: rt.restarts,
                        next_retry_ms: None,
                    };
                    drop(svcs);
                    self.push_internal_log(id, LogStream::Stderr, format!("[V2] 启动失败: {e}"))
                        .await;
                    self.emit_state(id).await;
                    return Err(e);
                }
            }
        };

        #[cfg(not(windows))]
        return Err("Windows-only Win32 Job Object supervisor".to_string());

        #[cfg(windows)]
        {
            info!(service = ?id, pid = spawned_pid, port, "spawned sidecar in Win32 Job Object");
            self.push_internal_log(
                id,
                LogStream::Stdout,
                format!(
                    "[V2] 已启动 {} (PID {}, 端口 {})",
                    id.display_name(),
                    spawned_pid,
                    port
                ),
            )
            .await;

            // Async stdout & stderr pipe readers
            self.spawn_pipe_reader(id, LogStream::Stdout, stdout_read);
            self.spawn_pipe_reader(id, LogStream::Stderr, stderr_read);

            // Spawn readiness probe task
            let sup = self.clone();
            tokio::spawn(async move {
                sup.monitor_readiness(id, port, generation).await;
            });

            self.emit_state(id).await;
            Ok(())
        }
    }

    pub async fn stop_service(self: &Arc<Self>, id: ServiceId) -> Result<(), String> {
        self.stop_or_sleep_service(id, ServiceState::Stopped).await
    }

    /// Gracefully puts a running service into `ServiceState::Sleeping` (0 MB RAM) after idle threshold.
    pub async fn sleep_service(self: &Arc<Self>, id: ServiceId) -> Result<(), String> {
        self.stop_or_sleep_service(id, ServiceState::Sleeping).await
    }

    async fn stop_or_sleep_service(
        self: &Arc<Self>,
        id: ServiceId,
        final_state: ServiceState,
    ) -> Result<(), String> {
        let cfg = self.get_config().await;
        let to_sleep = matches!(final_state, ServiceState::Sleeping);
        let should_stop = {
            let mut svcs = self.services.write().await;
            if let Some(rt) = svcs.get_mut(&id) {
                let already_target = rt.state == final_state && !has_active_job_procs(rt);
                if already_target {
                    false
                } else {
                    rt.generation = rt.generation.wrapping_add(1);
                    rt.sleep_pending = to_sleep;
                    rt.state = ServiceState::Stopping;
                    true
                }
            } else {
                false
            }
        };

        if !should_stop {
            return Ok(());
        }

        self.emit_state(id).await;

        if let Some(ref cfg) = cfg {
            let _ = send_graceful_http_shutdown(id, &self.http, cfg).await;
        }
        self.await_exit_or_terminate(id, final_state).await;
        Ok(())
    }

    pub async fn restart_service(self: &Arc<Self>, id: ServiceId) -> Result<(), String> {
        self.stop_service(id).await?;
        tokio::time::sleep(Duration::from_millis(250)).await;
        self.start_service(id).await
    }

    /// Writes `Session\DiskIOType=Posix` into `qBittorrent.ini` and gracefully reloads
    /// qBittorrent if it is currently active.
    pub async fn fix_qbittorrent_posix_io(self: &Arc<Self>) -> Result<String, String> {
        let cfg = self
            .get_config()
            .await
            .ok_or_else(|| "尚未配置安装目录".to_string())?;

        let modified = apply_posix_disk_io_fix(&cfg)?;
        if !modified {
            return Ok(
                "qBittorrent.ini 已配置 Session\\DiskIOType=Posix，无需重复修改。".to_string(),
            );
        }

        let qb_active = {
            let svcs = self.services.read().await;
            svcs.get(&ServiceId::Qbittorrent)
                .map(|rt| {
                    matches!(rt.state, ServiceState::Running | ServiceState::Starting)
                        || has_active_job_procs(rt)
                })
                .unwrap_or(false)
        };

        if qb_active {
            self.restart_service(ServiceId::Qbittorrent).await?;
            Ok("已写入 Session\\DiskIOType=Posix 并完成 qBittorrent 优雅重载。".to_string())
        } else {
            Ok("已写入 Session\\DiskIOType=Posix，下次启动 qBittorrent 时生效。".to_string())
        }
    }

    async fn await_exit_or_terminate(&self, id: ServiceId, final_state: ServiceState) {
        let notify = {
            let svcs = self.services.read().await;
            svcs.get(&id).map(|rt| rt.zero_notify.clone())
        };

        if let Some(notify) = notify {
            let deadline = Instant::now() + GRACEFUL_SHUTDOWN_TIMEOUT;
            loop {
                if !self.service_has_active_procs(id).await {
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let _ = tokio::time::timeout(
                    remaining.min(Duration::from_millis(300)),
                    notify.notified(),
                )
                .await;
            }
        }

        // Authoritative kernel check via QueryInformationJobObject; if still active, TerminateJobObject
        let sleeping = matches!(final_state, ServiceState::Sleeping);
        #[cfg(windows)]
        {
            let mut terminated = false;
            {
                let mut svcs = self.services.write().await;
                if let Some(rt) = svcs.get_mut(&id) {
                    if let Some(ref job) = rt.job {
                        if job.active_processes() > 0 {
                            warn!(service = ?id, "graceful HTTP shutdown timed out; terminating service Job Object");
                            job.terminate(1);
                            terminated = true;
                        }
                    }
                    rt.root_handle = None;
                    rt.pid = None;
                    rt.started_at = None;
                    rt.sleep_pending = false;
                    rt.state = final_state.clone();
                    rt.crash_tracker.reset();
                    rt.restarts = 0;

                    if terminated {
                        // Drop old terminated job and create a fresh one bound to the shared IOCP
                        rt.job = None;
                        match win_job::ServiceJob::new(id, &self.iocp) {
                            Ok(fresh) => rt.job = Some(fresh),
                            Err(e) => {
                                warn!(service = ?id, error = %e, "failed to recreate service job")
                            }
                        }
                    }
                }
            }
            if terminated {
                self.push_internal_log(
                    id,
                    LogStream::Stderr,
                    format!(
                        "[V2] {} 优雅退出超过 5 秒，已通过 Job Object 安全回收全部子进程树。",
                        id.display_name()
                    ),
                )
                .await;
            } else {
                let verb = if sleeping {
                    "已进入自动休眠 (0 MB)"
                } else {
                    "已优雅退出"
                };
                self.push_internal_log(
                    id,
                    LogStream::Stdout,
                    format!("[V2] {} {verb}。", id.display_name()),
                )
                .await;
            }
        }

        #[cfg(not(windows))]
        {
            let _ = sleeping;
            let mut svcs = self.services.write().await;
            if let Some(rt) = svcs.get_mut(&id) {
                rt.pid = None;
                rt.started_at = None;
                rt.sleep_pending = false;
                rt.state = final_state;
                rt.crash_tracker.reset();
                rt.restarts = 0;
            }
        }

        self.emit_state(id).await;
    }

    async fn service_has_active_procs(&self, id: ServiceId) -> bool {
        let svcs = self.services.read().await;
        svcs.get(&id).map(has_active_job_procs).unwrap_or(false)
    }

    async fn monitor_readiness(self: Arc<Self>, id: ServiceId, port: u16, generation: u64) {
        let deadline = Instant::now() + READINESS_TIMEOUT;
        while Instant::now() < deadline {
            {
                let svcs = self.services.read().await;
                let Some(rt) = svcs.get(&id) else { return };
                if rt.generation != generation || !matches!(rt.state, ServiceState::Starting) {
                    return;
                }
            }

            if is_local_port_open(port, Duration::from_millis(180)).await {
                let mut changed = false;
                {
                    let mut svcs = self.services.write().await;
                    if let Some(rt) = svcs.get_mut(&id) {
                        if rt.generation == generation && matches!(rt.state, ServiceState::Starting)
                        {
                            rt.state = ServiceState::Running;
                            rt.started_at = Some(Instant::now());
                            changed = true;
                        }
                    }
                }
                if changed {
                    self.push_internal_log(
                        id,
                        LogStream::Stdout,
                        format!("[V2] {} 端口 127.0.0.1:{port} 已就绪。", id.display_name()),
                    )
                    .await;
                    self.emit_state(id).await;
                    if id == ServiceId::Qbittorrent {
                        let sup_clone = self.clone();
                        tokio::spawn(async move {
                            if let Some(cfg) = sup_clone.get_config().await {
                                match sync_qb_doh_network_profile(&sup_clone.http, &cfg).await {
                                    Ok(count) => {
                                        sup_clone
                                            .push_internal_log(
                                                ServiceId::Qbittorrent,
                                                LogStream::Stdout,
                                                format!(
                                                    "[V2] 已通过 DoH 自动注入 {count} 个直连 IP Tracker 与 DHT 引导节点（纯 TCP + Posix IO，绕过 Fake-IP）。"
                                                ),
                                            )
                                            .await;
                                    }
                                    Err(err) => {
                                        sup_clone
                                            .push_internal_log(
                                                ServiceId::Qbittorrent,
                                                LogStream::Stderr,
                                                format!("[V2] DoH 直连 Tracker 注入跳过: {err}"),
                                            )
                                            .await;
                                    }
                                }
                            }
                        });
                    }
                }
                return;
            }

            tokio::time::sleep(READINESS_POLL_INTERVAL).await;
        }

        // If process is still alive after 20s (e.g. heavy first-boot DB migration), promote to Running
        // only if its port opened or log a readiness warning while keeping supervision active.
        let still_starting = {
            let svcs = self.services.read().await;
            svcs.get(&id)
                .map(|rt| {
                    rt.generation == generation
                        && matches!(rt.state, ServiceState::Starting)
                        && has_active_job_procs(rt)
                })
                .unwrap_or(false)
        };
        if still_starting {
            self.push_internal_log(
                id,
                LogStream::Stderr,
                format!(
                    "[V2] {} 超过 20 秒仍未监听端口 {port}（可能正在迁移数据库或首次初始化）。",
                    id.display_name()
                ),
            )
            .await;
        }
    }

    #[cfg(windows)]
    async fn handle_iocp_event(self: &Arc<Self>, ev: IocpEvent) {
        match ev {
            IocpEvent::NewProcess { service, pid } => {
                tracing::debug!(service = ?service, pid, "IOCP JOB_OBJECT_MSG_NEW_PROCESS");
            }
            IocpEvent::ProcessExit {
                service,
                pid,
                abnormal,
            } => {
                tracing::debug!(service = ?service, pid, abnormal, "IOCP process exited");
            }
            IocpEvent::ActiveProcessZero { service } => {
                let mut schedule_retry: Option<(u64, u64)> = None;
                let mut alert_exit: Option<Option<u32>> = None;

                {
                    let mut svcs = self.services.write().await;
                    let Some(rt) = svcs.get_mut(&service) else {
                        return;
                    };

                    // Always wake any waiter in stop_service / stop_all
                    rt.zero_notify.notify_waiters();

                    let exit_code = rt.root_handle.as_ref().and_then(win_job::query_exit_code);
                    rt.root_handle = None;
                    rt.pid = None;

                    match rt.state {
                        ServiceState::Stopping | ServiceState::Stopped | ServiceState::Sleeping => {
                            rt.started_at = None;
                            rt.state =
                                if rt.sleep_pending || matches!(rt.state, ServiceState::Sleeping) {
                                    ServiceState::Sleeping
                                } else {
                                    ServiceState::Stopped
                                };
                        }
                        ServiceState::Starting
                        | ServiceState::Running
                        | ServiceState::Crashed { .. } => {
                            let ran_long = rt
                                .started_at
                                .map(|t| t.elapsed() >= STABLE_RUN_RESET)
                                .unwrap_or(false);
                            if ran_long {
                                rt.crash_tracker.reset();
                            }
                            rt.started_at = None;

                            let (restarts, next_retry_ms) =
                                rt.crash_tracker.record_crash(Instant::now());
                            rt.restarts = restarts;
                            rt.state = ServiceState::Crashed {
                                exit_code,
                                restarts,
                                next_retry_ms,
                            };

                            if let Some(delay) = next_retry_ms {
                                schedule_retry = Some((rt.generation, delay));
                            } else {
                                alert_exit = Some(exit_code);
                            }
                        }
                    }
                }

                self.emit_state(service).await;

                if let Some((gen_at_crash, delay_ms)) = schedule_retry {
                    self.push_internal_log(
                        service,
                        LogStream::Stderr,
                        format!(
                            "[V2] {} 异常退出，将在 {}ms 后自动重启...",
                            service.display_name(),
                            delay_ms
                        ),
                    )
                    .await;
                    let sup = self.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        let should_retry = {
                            let svcs = sup.services.read().await;
                            svcs.get(&service)
                                .map(|rt| {
                                    rt.generation == gen_at_crash
                                        && matches!(rt.state, ServiceState::Crashed { .. })
                                })
                                .unwrap_or(false)
                        };
                        if should_retry {
                            let _ = sup.start_service(service).await;
                        }
                    });
                } else if let Some(code) = alert_exit {
                    self.push_internal_log(
                        service,
                        LogStream::Stderr,
                        format!(
                            "[V2] {} 在 5 分钟内连续崩溃 3 次（退出码 {:?}），已暂停自动重启，请查看日志后手动启动。",
                            service.display_name(),
                            code
                        ),
                    )
                    .await;
                    self.sink.on_crash_alert(service, code);
                }
            }
        }
    }

    #[cfg(windows)]
    fn spawn_pipe_reader(self: &Arc<Self>, id: ServiceId, stream: LogStream, file: std::fs::File) {
        let sup = self.clone();
        tokio::spawn(async move {
            let async_file = tokio::fs::File::from_std(file);
            let mut reader = BufReader::new(async_file);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf)
                            .trim_end_matches(['\r', '\n'])
                            .to_string();
                        if !line.is_empty() {
                            sup.push_internal_log(id, stream, line).await;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
    }

    async fn push_internal_log(&self, id: ServiceId, stream: LogStream, line: String) {
        let entry = LogLine {
            service: id,
            ts_ms: now_unix_ms(),
            stream,
            line,
        };
        {
            let mut svcs = self.services.write().await;
            if let Some(rt) = svcs.get_mut(&id) {
                rt.logs.push(entry.clone());
            }
        }
        let _ = self.log_tx.send(entry);
    }

    async fn emit_state(&self, changed: ServiceId) {
        let all = self.all_statuses().await;
        if let Some(one) = all.iter().find(|s| s.id == changed).cloned() {
            self.sink.on_state_changed(one, all);
        }
    }
}

#[cfg(windows)]
impl Drop for Supervisor {
    fn drop(&mut self) {
        self.iocp.post_shutdown();
    }
}

fn has_active_job_procs(rt: &ServiceRuntime) -> bool {
    #[cfg(windows)]
    {
        rt.job
            .as_ref()
            .map(|j| j.active_processes() > 0)
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = rt;
        false
    }
}

fn build_status(
    id: ServiceId,
    cfg: Option<&LightingConfig>,
    rt: Option<&ServiceRuntime>,
) -> ServiceStatus {
    let enabled = cfg.map(|c| c.is_service_enabled(id)).unwrap_or(true);
    let port = cfg
        .map(|c| c.port_for(id))
        .unwrap_or_else(|| LightingConfig::default_for_dir(PathBuf::new()).port_for(id));
    let engine_kind = cfg.map(|c| c.download_engine).unwrap_or_default();
    let webui_url =
        if id == ServiceId::Qbittorrent && engine_kind == DownloadEngineKind::EmbeddedRqbit {
            String::new()
        } else {
            format!("http://127.0.0.1:{port}")
        };
    let (state, pid, uptime_secs, restarts) = match rt {
        Some(r) => (
            r.state.clone(),
            r.pid,
            r.started_at.map(|t| t.elapsed().as_secs()),
            r.restarts,
        ),
        None => (ServiceState::Stopped, None, None, 0),
    };

    ServiceStatus {
        id,
        name: id.display_name_for(engine_kind).to_string(),
        enabled,
        port: if id == ServiceId::Qbittorrent && engine_kind == DownloadEngineKind::EmbeddedRqbit {
            0
        } else {
            port
        },
        state,
        pid,
        uptime_secs,
        restarts,
        webui_url,
    }
}

pub fn build_launch_spec(id: ServiceId, cfg: &LightingConfig) -> ServiceLaunchSpec {
    let apps = cfg.apps_dir();
    let config_root = cfg.resolve_config_dir();

    match id {
        ServiceId::Qbittorrent => {
            let engine = create_download_engine(cfg.download_engine);
            engine.launch_spec(cfg)
        }
        ServiceId::Prowlarr => ServiceLaunchSpec {
            exe: apps.join("prowlarr").join("Prowlarr.Console.exe"),
            args: vec![
                "-nobrowser".to_string(),
                format!("-data={}", config_root.join("prowlarr").display()),
            ],
            work_dir: apps.join("prowlarr"),
            env_overrides: dotnet_env_overrides(cfg.dotnet_heap_hard_limit_mb),
        },
    }
}

pub fn dotnet_env_overrides(heap_hard_limit_mb: u64) -> Vec<(String, String)> {
    let mut vars = vec![
        ("DOTNET_GCConserveMemory".to_string(), "9".to_string()),
        ("DOTNET_TieredPGO".to_string(), "1".to_string()),
    ];
    if heap_hard_limit_mb > 0 {
        let bytes = heap_hard_limit_mb.saturating_mul(1024 * 1024);
        vars.push(("DOTNET_GCHeapHardLimit".to_string(), format!("{bytes:x}")));
    }
    vars
}

pub async fn send_graceful_http_shutdown(
    id: ServiceId,
    http: &reqwest::Client,
    cfg: &LightingConfig,
) -> Result<(), String> {
    let config_root = cfg.resolve_config_dir();
    match id {
        ServiceId::Qbittorrent => {
            let engine = create_download_engine(cfg.download_engine);
            engine.graceful_shutdown(http, cfg).await
        }
        ServiceId::Prowlarr => {
            if let Some(key) =
                read_servarr_api_key(&config_root.join("prowlarr").join("config.xml"))
            {
                let url = format!(
                    "http://127.0.0.1:{}/api/v1/system/shutdown",
                    cfg.ports.prowlarr
                );
                let _ = http
                    .post(&url)
                    .header("X-Api-Key", key)
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await;
            }
            Ok(())
        }
    }
}

/// Probes whether `127.0.0.1:<port>` accepts a TCP connection within `timeout`.
pub async fn probe_tcp_port(port: u16, timeout: Duration) -> bool {
    tokio::time::timeout(timeout, TcpStream::connect(("127.0.0.1", port)))
        .await
        .map(|res| res.is_ok())
        .unwrap_or(false)
}

async fn is_local_port_open(port: u16, timeout: Duration) -> bool {
    probe_tcp_port(port, timeout).await
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Quotes a single argument following Windows `CommandLineToArgvW` rules.
pub fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds a case-insensitively sorted UTF-16LE environment block terminated by `\0\0`
/// as required by `CreateProcessW` with `CREATE_UNICODE_ENVIRONMENT`.
pub fn build_utf16_env_block(
    base: impl IntoIterator<Item = (String, String)>,
    overrides: &[(String, String)],
) -> Vec<u16> {
    let mut merged: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (k, v) in base {
        merged.insert(k.to_ascii_uppercase(), (k, v));
    }
    for (k, v) in overrides {
        merged.insert(k.to_ascii_uppercase(), (k.clone(), v.clone()));
    }

    let mut block: Vec<u16> = Vec::new();
    for (_upper, (k, v)) in merged {
        block.extend(k.encode_utf16());
        block.push(b'=' as u16);
        block.extend(v.encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(windows)]
mod win_job {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::sync::Mutex;

    use tokio::sync::mpsc;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, SetHandleInformation, BOOL, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT,
        INVALID_HANDLE_VALUE, STILL_ACTIVE,
    };
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectAssociateCompletionPortInformation,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::SystemServices::{
        JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS, JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO,
        JOB_OBJECT_MSG_EXIT_PROCESS, JOB_OBJECT_MSG_NEW_PROCESS,
    };
    use windows::Win32::System::Threading::{
        CreateProcessW, GetExitCodeProcess, ResumeThread, TerminateProcess,
        BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED,
        CREATE_UNICODE_ENVIRONMENT, INFINITE, PROCESS_INFORMATION, STARTF_USESHOWWINDOW,
        STARTF_USESTDHANDLES, STARTUPINFOW,
    };
    use windows::Win32::System::IO::{
        CreateIoCompletionPort, GetQueuedCompletionStatus, PostQueuedCompletionStatus,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    use super::{build_utf16_env_block, quote_win_arg, IocpEvent};
    use crate::download_engine::ServiceLaunchSpec;
    use crate::state::ServiceId;

    const IOCP_SHUTDOWN_KEY: usize = 0xFFFF;

    pub struct OwnedHandle(HANDLE);

    unsafe impl Send for OwnedHandle {}
    unsafe impl Sync for OwnedHandle {}

    impl OwnedHandle {
        pub fn raw(&self) -> HANDLE {
            self.0
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() && self.0 != HANDLE::default() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    pub struct IocpHandle(HANDLE);

    unsafe impl Send for IocpHandle {}
    unsafe impl Sync for IocpHandle {}

    impl IocpHandle {
        pub fn new() -> Result<Self, String> {
            let handle = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
                .map_err(|e| format!("CreateIoCompletionPort failed: {e}"))?;
            Ok(Self(handle))
        }

        pub fn raw(&self) -> HANDLE {
            self.0
        }

        pub fn post_shutdown(&self) {
            unsafe {
                let _ = PostQueuedCompletionStatus(self.0, 0, IOCP_SHUTDOWN_KEY, None);
            }
        }
    }

    impl Drop for IocpHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() && self.0 != HANDLE::default() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    pub struct ServiceJob {
        handle: HANDLE,
    }

    unsafe impl Send for ServiceJob {}
    unsafe impl Sync for ServiceJob {}

    impl ServiceJob {
        pub fn new(service: ServiceId, iocp: &IocpHandle) -> Result<Self, String> {
            let handle = unsafe { CreateJobObjectW(None, None) }
                .map_err(|e| format!("CreateJobObjectW failed: {e}"))?;

            // Enable KILL_ON_JOB_CLOSE without BREAKAWAY_OK so nested child trees stay jailed.
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            }
            .map_err(|e| {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                format!("SetInformationJobObject(ExtendedLimit) failed: {e}")
            })?;

            // Associate with shared IOCP using ServiceId as CompletionKey BEFORE spawning processes.
            let assoc = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
                CompletionKey: service.as_completion_key() as *mut c_void,
                CompletionPort: iocp.raw(),
            };
            unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectAssociateCompletionPortInformation,
                    &assoc as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>() as u32,
                )
            }
            .map_err(|e| {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                format!("SetInformationJobObject(AssociateCompletionPort) failed: {e}")
            })?;

            Ok(Self { handle })
        }

        pub fn assign(&self, process_handle: HANDLE) -> Result<(), String> {
            unsafe { AssignProcessToJobObject(self.handle, process_handle) }
                .map_err(|e| format!("AssignProcessToJobObject failed: {e}"))
        }

        pub fn active_processes(&self) -> u32 {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let ok = unsafe {
                QueryInformationJobObject(
                    self.handle,
                    JobObjectBasicAccountingInformation,
                    &mut info as *mut _ as *mut c_void,
                    std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    None,
                )
            };
            if ok.is_ok() {
                info.ActiveProcesses
            } else {
                0
            }
        }

        pub fn terminate(&self, exit_code: u32) {
            unsafe {
                let _ = TerminateJobObject(self.handle, exit_code);
            }
        }
    }

    impl Drop for ServiceJob {
        fn drop(&mut self) {
            if !self.handle.is_invalid() && self.handle != HANDLE::default() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    pub struct SpawnedProcess {
        pub pid: u32,
        pub process_handle: OwnedHandle,
        pub stdout_read: std::fs::File,
        pub stderr_read: std::fs::File,
    }

    pub fn query_exit_code(handle: &OwnedHandle) -> Option<u32> {
        let mut code: u32 = 0;
        let ok = unsafe { GetExitCodeProcess(handle.raw(), &mut code) };
        if ok.is_ok() && code != STILL_ACTIVE.0 as u32 {
            Some(code)
        } else {
            None
        }
    }

    pub fn run_iocp_loop(iocp: &IocpHandle, tx: mpsc::UnboundedSender<IocpEvent>) {
        loop {
            let mut msg_id: u32 = 0;
            let mut completion_key: usize = 0;
            let mut overlapped = std::ptr::null_mut();

            let res = unsafe {
                GetQueuedCompletionStatus(
                    iocp.raw(),
                    &mut msg_id,
                    &mut completion_key,
                    &mut overlapped,
                    INFINITE,
                )
            };
            if res.is_err() {
                break;
            }
            if completion_key == IOCP_SHUTDOWN_KEY {
                break;
            }
            let Some(service) = ServiceId::from_completion_key(completion_key) else {
                continue;
            };
            let pid = overlapped as usize as u32;

            let event = match msg_id {
                JOB_OBJECT_MSG_NEW_PROCESS => Some(IocpEvent::NewProcess { service, pid }),
                JOB_OBJECT_MSG_EXIT_PROCESS => Some(IocpEvent::ProcessExit {
                    service,
                    pid,
                    abnormal: false,
                }),
                JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS => Some(IocpEvent::ProcessExit {
                    service,
                    pid,
                    abnormal: true,
                }),
                JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO => {
                    Some(IocpEvent::ActiveProcessZero { service })
                }
                _ => None,
            };

            if let Some(ev) = event {
                if tx.send(ev).is_err() {
                    break;
                }
            }
        }
    }

    fn to_wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn path_to_wide_nul(p: &std::path::Path) -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Race-free & handle-leak-free Win32 spawn:
    /// - Serialized behind `spawn_mutex` so inheritable write handles never leak across concurrent spawns
    /// - Binds `hStdInput` to an open inheritable `NUL` handle
    /// - Passes `CREATE_SUSPENDED | CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS | CREATE_UNICODE_ENVIRONMENT`
    /// - Calls `AssignProcessToJobObject` BEFORE `ResumeThread`
    pub fn spawn_in_job(
        spec: &ServiceLaunchSpec,
        job: &ServiceJob,
        spawn_mutex: &Mutex<()>,
    ) -> Result<SpawnedProcess, String> {
        let _guard = spawn_mutex
            .lock()
            .map_err(|_| "spawn_mutex poisoned".to_string())?;

        let inherit_sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: BOOL(1),
        };

        let mut stdout_read = HANDLE::default();
        let mut stdout_write = HANDLE::default();
        unsafe { CreatePipe(&mut stdout_read, &mut stdout_write, Some(&inherit_sa), 0) }
            .map_err(|e| format!("CreatePipe(stdout) failed: {e}"))?;
        let stdout_read_guard = OwnedHandle(stdout_read);
        let stdout_write_guard = OwnedHandle(stdout_write);

        let mut stderr_read = HANDLE::default();
        let mut stderr_write = HANDLE::default();
        unsafe { CreatePipe(&mut stderr_read, &mut stderr_write, Some(&inherit_sa), 0) }
            .map_err(|e| format!("CreatePipe(stderr) failed: {e}"))?;
        let stderr_read_guard = OwnedHandle(stderr_read);
        let stderr_write_guard = OwnedHandle(stderr_write);

        // Parent read ends must NEVER be inherited by children.
        unsafe {
            SetHandleInformation(
                stdout_read_guard.raw(),
                HANDLE_FLAG_INHERIT.0,
                HANDLE_FLAGS(0),
            )
            .map_err(|e| format!("SetHandleInformation(stdout) failed: {e}"))?;
            SetHandleInformation(
                stderr_read_guard.raw(),
                HANDLE_FLAG_INHERIT.0,
                HANDLE_FLAGS(0),
            )
            .map_err(|e| format!("SetHandleInformation(stderr) failed: {e}"))?;
        }

        // Open inheritable NUL handle for stdin so STARTF_USESTDHANDLES has a valid hStdInput.
        let nul_wide = to_wide_nul("NUL");
        let nul_handle = unsafe {
            CreateFileW(
                PCWSTR(nul_wide.as_ptr()),
                FILE_GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                Some(&inherit_sa),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(|e| format!("CreateFileW(NUL) failed: {e}"))?;
        let nul_guard = OwnedHandle(nul_handle);

        let mut cmd_parts = Vec::with_capacity(1 + spec.args.len());
        cmd_parts.push(quote_win_arg(&spec.exe.display().to_string()));
        for a in &spec.args {
            cmd_parts.push(quote_win_arg(a));
        }
        let mut cmd_wide = to_wide_nul(&cmd_parts.join(" "));
        let cwd_wide = path_to_wide_nul(&spec.work_dir);
        let env_block = build_utf16_env_block(std::env::vars(), &spec.env_overrides);

        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW,
            wShowWindow: SW_HIDE.0 as u16,
            hStdInput: nul_guard.raw(),
            hStdOutput: stdout_write_guard.raw(),
            hStdError: stderr_write_guard.raw(),
            ..Default::default()
        };
        let mut proc_info = PROCESS_INFORMATION::default();

        let creation_flags = CREATE_SUSPENDED
            | CREATE_NO_WINDOW
            | BELOW_NORMAL_PRIORITY_CLASS
            | CREATE_UNICODE_ENVIRONMENT;

        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                PWSTR(cmd_wide.as_mut_ptr()),
                None,
                None,
                true,
                creation_flags,
                Some(env_block.as_ptr() as *const c_void),
                PCWSTR(cwd_wide.as_ptr()),
                &startup,
                &mut proc_info,
            )
        }
        .map_err(|e| format!("CreateProcessW({}) failed: {e}", spec.exe.display()))?;

        let process_guard = OwnedHandle(proc_info.hProcess);
        let thread_guard = OwnedHandle(proc_info.hThread);

        // Assign to Job Object BEFORE resuming the primary thread (zero child-escape window!).
        if let Err(e) = job.assign(process_guard.raw()) {
            unsafe {
                let _ = TerminateProcess(process_guard.raw(), 1);
            }
            return Err(e);
        }

        let prev_suspend = unsafe { ResumeThread(thread_guard.raw()) };
        if prev_suspend == u32::MAX {
            unsafe {
                let _ = TerminateProcess(process_guard.raw(), 1);
            }
            return Err("ResumeThread failed".to_string());
        }

        // Explicitly close parent copies of child-inherited handles while holding spawn_mutex.
        drop(thread_guard);
        drop(nul_guard);
        drop(stdout_write_guard);
        drop(stderr_write_guard);

        // Transfer ownership of read ends into std::fs::File
        let stdout_raw = stdout_read_guard.raw().0;
        let stderr_raw = stderr_read_guard.raw().0;
        std::mem::forget(stdout_read_guard);
        std::mem::forget(stderr_read_guard);

        let stdout_file = unsafe { std::fs::File::from_raw_handle(stdout_raw) };
        let stderr_file = unsafe { std::fs::File::from_raw_handle(stderr_raw) };

        Ok(SpawnedProcess {
            pid: proc_info.dwProcessId,
            process_handle: process_guard,
            stdout_read: stdout_file,
            stderr_read: stderr_file,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn supervisor_initializes_and_reports_default_stopped_statuses() {
        let sup = Supervisor::new(None, Arc::new(NoopSink)).unwrap();
        let statuses = sup.all_statuses().await;
        assert_eq!(statuses.len(), 2);
        assert!(statuses
            .iter()
            .all(|s| matches!(s.state, ServiceState::Stopped)));
    }

    #[tokio::test]
    async fn sleep_service_transitions_to_sleeping_and_broadcasts_log() {
        let sup = Supervisor::new(None, Arc::new(NoopSink)).unwrap();
        let mut rx = sup.subscribe_logs();

        sup.sleep_service(ServiceId::Prowlarr).await.unwrap();
        let statuses = sup.all_statuses().await;
        let prowlarr = statuses
            .iter()
            .find(|s| s.id == ServiceId::Prowlarr)
            .unwrap();
        assert_eq!(prowlarr.state, ServiceState::Sleeping);

        let line = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("expected log broadcast")
            .unwrap();
        assert_eq!(line.service, ServiceId::Prowlarr);
        assert!(line.line.contains("休眠"));

        sup.clear_logs(ServiceId::Prowlarr).await;
        assert!(sup.get_logs(ServiceId::Prowlarr, 50).await.is_empty());
    }

    #[test]
    fn ring_buffer_caps_at_capacity() {
        let mut rb = RingBuffer::new(3);
        for i in 0..5 {
            rb.push(LogLine {
                service: ServiceId::Prowlarr,
                ts_ms: i,
                stream: LogStream::Stdout,
                line: format!("line-{i}"),
            });
        }
        assert_eq!(rb.len(), 3);
        let tail = rb.tail(10);
        assert_eq!(tail.len(), 3);
        assert_eq!(tail[0].line, "line-2");
        assert_eq!(tail[2].line, "line-4");
    }

    #[test]
    fn crash_backoff_follows_2s_5s_15s_and_caps_at_3() {
        let mut tracker = CrashTracker::default();
        let t0 = Instant::now();
        assert_eq!(tracker.record_crash(t0), (1, Some(2_000)));
        assert_eq!(
            tracker.record_crash(t0 + Duration::from_secs(5)),
            (2, Some(5_000))
        );
        assert_eq!(
            tracker.record_crash(t0 + Duration::from_secs(15)),
            (3, Some(15_000))
        );
        assert_eq!(
            tracker.record_crash(t0 + Duration::from_secs(30)),
            (3, None)
        );
        tracker.reset();
        assert_eq!(
            tracker.record_crash(t0 + Duration::from_secs(40)),
            (1, Some(2_000))
        );
    }

    #[test]
    fn quote_win_arg_handles_spaces_and_quotes() {
        assert_eq!(quote_win_arg("-nobrowser"), "-nobrowser");
        assert_eq!(
            quote_win_arg("-data=D:\\My Media\\config"),
            "\"-data=D:\\My Media\\config\""
        );
        assert_eq!(quote_win_arg("a\"b\\"), "\"a\\\"b\\\\\"");
    }

    #[test]
    fn utf16_env_block_is_sorted_and_overrides_case_insensitively() {
        let base = vec![
            ("path".to_string(), "C:\\Windows".to_string()),
            ("DOTNET_GCConserveMemory".to_string(), "0".to_string()),
        ];
        let overrides = vec![
            ("dotnet_gcconservememory".to_string(), "9".to_string()),
            ("AAA_FIRST".to_string(), "1".to_string()),
        ];
        let block = build_utf16_env_block(base, &overrides);
        let decoded = String::from_utf16(&block).unwrap();
        let entries: Vec<&str> = decoded.split('\0').filter(|s| !s.is_empty()).collect();
        assert_eq!(
            entries,
            vec![
                "AAA_FIRST=1",
                "dotnet_gcconservememory=9",
                "path=C:\\Windows"
            ]
        );
        assert!(block.ends_with(&[0, 0]));
    }

    #[tokio::test]
    async fn mock_http_graceful_shutdown_hits_exact_endpoints() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_dir = dir.path().join("config");
        std::fs::create_dir_all(cfg_dir.join("prowlarr")).unwrap();
        std::fs::write(
            cfg_dir.join("prowlarr").join("config.xml"),
            "<Config><ApiKey>prowlarr-secret</ApiKey></Config>",
        )
        .unwrap();

        async fn spawn_capture_server() -> (u16, tokio::task::JoinHandle<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                    .await;
                String::from_utf8_lossy(&buf[..n]).to_string()
            });
            (port, handle)
        }

        let (qb_port, qb_req) = spawn_capture_server().await;
        let (prowlarr_port, prowlarr_req) = spawn_capture_server().await;

        let mut cfg = LightingConfig::default_for_dir(dir.path().to_path_buf());
        cfg.download_engine = DownloadEngineKind::Qbittorrent;
        cfg.ports.qbittorrent = qb_port;
        cfg.ports.prowlarr = prowlarr_port;

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        send_graceful_http_shutdown(ServiceId::Qbittorrent, &client, &cfg)
            .await
            .unwrap();
        send_graceful_http_shutdown(ServiceId::Prowlarr, &client, &cfg)
            .await
            .unwrap();

        let qb_raw = qb_req.await.unwrap();
        assert!(qb_raw.starts_with("POST /api/v2/app/shutdown "));

        let prowlarr_raw = prowlarr_req.await.unwrap();
        assert!(prowlarr_raw.starts_with("POST /api/v1/system/shutdown "));
        assert!(prowlarr_raw
            .to_ascii_lowercase()
            .contains("x-api-key: prowlarr-secret"));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_job_object_iocp_captures_stdout_and_reaps_child_tree() {
        let iocp = Arc::new(win_job::IocpHandle::new().unwrap());
        let (tx, mut rx) = mpsc::unbounded_channel::<IocpEvent>();
        let iocp_bg = iocp.clone();
        let watcher = std::thread::spawn(move || win_job::run_iocp_loop(&iocp_bg, tx));

        let job = win_job::ServiceJob::new(ServiceId::Prowlarr, &iocp).unwrap();
        let spawn_mutex = StdMutex::new(());

        let spec = ServiceLaunchSpec {
            exe: PathBuf::from(r"C:\Windows\System32\cmd.exe"),
            args: vec![
                "/C".to_string(),
                "echo hello-lighting-job & ping -n 20 127.0.0.1 >nul".to_string(),
            ],
            work_dir: PathBuf::from(r"C:\Windows\System32"),
            env_overrides: vec![("LIGHTING_TEST_VAR".to_string(), "ok".to_string())],
        };

        let spawned = win_job::spawn_in_job(&spec, &job, &spawn_mutex).unwrap();
        assert!(job.active_processes() >= 1);

        let mut reader = BufReader::new(tokio::fs::File::from_std(spawned.stdout_read));
        let mut first_line = String::new();
        tokio::time::timeout(Duration::from_secs(3), reader.read_line(&mut first_line))
            .await
            .unwrap()
            .unwrap();
        assert!(
            first_line.contains("hello-lighting-job"),
            "unexpected stdout: {first_line:?}"
        );

        job.terminate(1);

        let mut saw_zero = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(250), rx.recv()).await
            {
                if matches!(
                    ev,
                    IocpEvent::ActiveProcessZero {
                        service: ServiceId::Prowlarr
                    }
                ) {
                    saw_zero = true;
                    break;
                }
            }
            if job.active_processes() == 0 {
                saw_zero = true;
                break;
            }
        }
        assert!(
            saw_zero,
            "expected ActiveProcessZero after TerminateJobObject"
        );
        assert_eq!(job.active_processes(), 0);

        iocp.post_shutdown();
        watcher.join().unwrap();
    }
}
