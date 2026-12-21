use std::io::Write;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, Notify};

pub const DEFAULT_MUTEX_NAME: &str = r"Global\LightingArrsSingleInstance";
pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\LightingArrsControl";

/// Result of attempting to acquire the application single-instance lock.
pub enum SingleInstanceResult {
    /// We own the primary instance mutex and Named Pipe listener.
    Primary(SingleInstanceGuard),
    /// Another instance is already running; `"SHOW\n"` has been dispatched to it.
    AlreadyRunning,
}

/// Entry point for Windows single-instance coordination (`CreateMutexW` + Named Pipe).
pub struct SingleInstance;

impl SingleInstance {
    /// Acquires the global MediaStack V2 mutex. If already held, signals the running instance
    /// via `\\.\pipe\MediaStackV2Control` to open/focus its main window and returns `AlreadyRunning`.
    pub fn acquire() -> Result<SingleInstanceResult, String> {
        Self::acquire_with_names(DEFAULT_MUTEX_NAME, DEFAULT_PIPE_NAME)
    }

    /// Parameterized constructor for isolated unit/integration tests.
    pub fn acquire_with_names(
        mutex_name: &str,
        pipe_name: &str,
    ) -> Result<SingleInstanceResult, String> {
        #[cfg(windows)]
        {
            let mutex = win_mutex::try_create_mutex(mutex_name)?;
            if mutex.already_existed {
                // Best-effort notify primary instance to open/focus its window
                let _ = notify_running_instance(pipe_name);
                return Ok(SingleInstanceResult::AlreadyRunning);
            }

            let (show_tx, show_rx) = mpsc::unbounded_channel();
            let shutdown = Arc::new(Notify::new());

            Ok(SingleInstanceResult::Primary(SingleInstanceGuard {
                _mutex: mutex,
                pipe_name: pipe_name.to_string(),
                show_tx: Some(show_tx),
                show_rx: Some(show_rx),
                shutdown,
            }))
        }
        #[cfg(not(windows))]
        {
            let _ = (mutex_name, pipe_name);
            let (show_tx, show_rx) = mpsc::unbounded_channel();
            Ok(SingleInstanceResult::Primary(SingleInstanceGuard {
                pipe_name: pipe_name.to_string(),
                show_tx: Some(show_tx),
                show_rx: Some(show_rx),
                shutdown: Arc::new(Notify::new()),
            }))
        }
    }
}

/// Owned guard for the primary instance. Holding this keeps the Win32 mutex alive;
/// calling `start_listener()` spawns the async Named Pipe listener on the active Tokio runtime.
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    _mutex: win_mutex::OwnedMutex,
    pipe_name: String,
    show_tx: Option<mpsc::UnboundedSender<()>>,
    show_rx: Option<mpsc::UnboundedReceiver<()>>,
    shutdown: Arc<Notify>,
}

impl SingleInstanceGuard {
    /// Starts the async Named Pipe server on the current Tokio runtime and returns the
    /// receiver that yields `()` whenever a second instance sends `"SHOW"`.
    pub fn start_listener(&mut self) -> Option<mpsc::UnboundedReceiver<()>> {
        let tx = self.show_tx.take()?;
        let rx = self.show_rx.take()?;
        let pipe_name = self.pipe_name.clone();
        let shutdown = self.shutdown.clone();

        #[cfg(windows)]
        tokio::spawn(async move {
            run_pipe_server(pipe_name, tx, shutdown).await;
        });

        #[cfg(not(windows))]
        let _ = (pipe_name, tx, shutdown);

        Some(rx)
    }

    /// Signals the Named Pipe server task to stop cleanly.
    pub fn shutdown(&self) {
        self.shutdown.notify_waiters();
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.shutdown.notify_waiters();
    }
}

fn notify_running_instance(pipe_name: &str) -> std::io::Result<()> {
    // Brief retry loop in case primary is right between pipe accept cycles
    for attempt in 0..5 {
        match std::fs::OpenOptions::new().write(true).open(pipe_name) {
            Ok(mut pipe) => {
                pipe.write_all(b"SHOW\n")?;
                pipe.flush()?;
                return Ok(());
            }
            Err(_) if attempt < 4 => {
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(windows)]
async fn run_pipe_server(
    pipe_name: String,
    show_tx: mpsc::UnboundedSender<()>,
    shutdown: Arc<Notify>,
) {
    use tokio::net::windows::named_pipe::ServerOptions;

    let mut first = true;
    loop {
        let server = match ServerOptions::new()
            .first_pipe_instance(first)
            .create(&pipe_name)
        {
            Ok(s) => {
                first = false;
                s
            }
            Err(e) => {
                tracing::warn!(pipe = %pipe_name, error = %e, "failed to create single-instance named pipe");
                break;
            }
        };

        let connected = tokio::select! {
            res = server.connect() => res,
            _ = shutdown.notified() => break,
        };

        if connected.is_err() {
            continue;
        }

        let tx = show_tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(server);
            let mut line = String::new();
            if tokio::time::timeout(
                std::time::Duration::from_secs(2),
                reader.read_line(&mut line),
            )
            .await
            .is_ok()
                && line.trim().eq_ignore_ascii_case("SHOW")
            {
                let _ = tx.send(());
            }
        });
    }
}

#[cfg(windows)]
mod win_mutex {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows::Win32::System::Threading::CreateMutexW;

    pub struct OwnedMutex {
        handle: HANDLE,
        pub already_existed: bool,
    }

    unsafe impl Send for OwnedMutex {}
    unsafe impl Sync for OwnedMutex {}

    impl Drop for OwnedMutex {
        fn drop(&mut self) {
            if !self.handle.is_invalid() && self.handle != HANDLE::default() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    pub fn try_create_mutex(name: &str) -> Result<OwnedMutex, String> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("CreateMutexW({name}) failed: {e}"))?;
        let already_existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        Ok(OwnedMutex {
            handle,
            already_existed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[cfg(windows)]
    #[tokio::test]
    async fn second_instance_signals_primary_over_named_pipe() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let mutex_name = format!(r"Local\MediaStackTestMutex_{nonce}");
        let pipe_name = format!(r"\\.\pipe\MediaStackTestPipe_{nonce}");

        let primary = SingleInstance::acquire_with_names(&mutex_name, &pipe_name).unwrap();
        let mut guard = match primary {
            SingleInstanceResult::Primary(g) => g,
            SingleInstanceResult::AlreadyRunning => panic!("first instance must be Primary"),
        };

        let mut show_rx = guard.start_listener().expect("listener receiver");
        // Give the pipe server task a moment to create the pipe instance
        tokio::time::sleep(Duration::from_millis(40)).await;

        let m2 = mutex_name.clone();
        let p2 = pipe_name.clone();
        let second = tokio::task::spawn_blocking(move || {
            SingleInstance::acquire_with_names(&m2, &p2).unwrap()
        })
        .await
        .unwrap();
        assert!(matches!(second, SingleInstanceResult::AlreadyRunning));

        let received = tokio::time::timeout(Duration::from_secs(2), show_rx.recv())
            .await
            .expect("timed out waiting for SHOW over named pipe");
        assert_eq!(received, Some(()));

        guard.shutdown();
    }
}
