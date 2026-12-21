//! Dedicated 0%-CPU Win32 system tray message pump thread (`tray-icon` + procedural RGBA icons).

use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;

use lighting_arrs_core::{ServiceState, ServiceStatus};
use tokio::sync::mpsc as tokio_mpsc;
use tracing::warn;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

#[cfg(windows)]
const WM_TRAY_UPDATE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

#[derive(Debug, Clone)]
pub enum TrayCommand {
    OpenUi,
    StartAll,
    StopAll,
    OpenWebUi(String),
    OpenInstallDir,
    ToggleAutostart,
    QuitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayVisualState {
    Green,
    Amber,
    Red,
    Gray,
}

enum TrayUpdate {
    Statuses(Vec<ServiceStatus>),
    Autostart(bool),
    Shutdown,
}

pub struct TrayHandle {
    tx: mpsc::Sender<TrayUpdate>,
    #[cfg(windows)]
    thread_id: u32,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl TrayHandle {
    pub fn spawn(
        initial_autostart: bool,
    ) -> Result<(Self, tokio_mpsc::UnboundedReceiver<TrayCommand>), String> {
        let (update_tx, update_rx) = mpsc::channel::<TrayUpdate>();
        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel::<TrayCommand>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<u32, String>>();

        let join = std::thread::Builder::new()
            .name("lighting-tray".to_string())
            .spawn(move || {
                run_tray_thread(initial_autostart, update_rx, cmd_tx, ready_tx);
            })
            .map_err(|e| format!("Failed to spawn lighting-tray thread: {e}"))?;

        let thread_id = ready_rx
            .recv()
            .map_err(|_| "lighting-tray thread exited before ready".to_string())??;

        Ok((
            Self {
                tx: update_tx,
                #[cfg(windows)]
                thread_id,
                join: Mutex::new(Some(join)),
            },
            cmd_rx,
        ))
    }

    pub fn update_statuses(&self, statuses: Vec<ServiceStatus>) {
        let _ = self.tx.send(TrayUpdate::Statuses(statuses));
        self.wake_thread();
    }

    pub fn sync_autostart(&self, enabled: bool) {
        let _ = self.tx.send(TrayUpdate::Autostart(enabled));
        self.wake_thread();
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(TrayUpdate::Shutdown);
        self.wake_thread();
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Ok(mut guard) = self.join.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }

    fn wake_thread(&self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
            let _ = PostThreadMessageW(self.thread_id, WM_TRAY_UPDATE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Procedurally generates a crisp 32x32 RGBA lightning-bolt disc icon (zero image crate overhead).
fn build_tray_icon(ring_rgb: [u8; 3], bolt_rgb: [u8; 3]) -> Result<Icon, String> {
    const W: u32 = 32;
    const H: u32 = 32;
    let mut rgba = vec![0u8; (W * H * 4) as usize];

    for y in 0..H {
        for x in 0..W {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let r = (dx * dx + dy * dy).sqrt();
            let idx = ((y * W + x) * 4) as usize;
            if r <= 14.5 {
                let fy = y as f32;
                let fx = x as f32;
                let in_bolt = (fy >= 5.5
                    && fy <= 16.5
                    && fx >= 17.5 - (fy - 5.5) * 0.72
                    && fx <= 22.8 - (fy - 5.5) * 0.55)
                    || (fy >= 14.0 && fy <= 17.2 && fx >= 10.0 && fx <= 22.0)
                    || (fy >= 15.5
                        && fy <= 26.5
                        && fx >= 14.8 - (fy - 15.5) * 0.55
                        && fx <= 20.0 - (fy - 15.5) * 0.72);
                let (rgb, a) = if in_bolt {
                    (bolt_rgb, 255)
                } else if r >= 12.6 {
                    (ring_rgb, 255)
                } else {
                    ([18, 18, 22], 255)
                };
                rgba[idx] = rgb[0];
                rgba[idx + 1] = rgb[1];
                rgba[idx + 2] = rgb[2];
                rgba[idx + 3] = a;
            }
        }
    }

    Icon::from_rgba(rgba, W, H).map_err(|e| format!("Tray icon creation failed: {e}"))
}

fn run_tray_thread(
    initial_autostart: bool,
    update_rx: mpsc::Receiver<TrayUpdate>,
    cmd_tx: tokio_mpsc::UnboundedSender<TrayCommand>,
    ready_tx: mpsc::Sender<Result<u32, String>>,
) {
    #[cfg(windows)]
    let tid = unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_NOREMOVE};
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
        GetCurrentThreadId()
    };
    #[cfg(not(windows))]
    let tid = 0u32;

    let icon_green = match build_tray_icon([48, 209, 88], [255, 214, 10]) {
        Ok(i) => i,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let icon_amber = match build_tray_icon([255, 159, 10], [255, 214, 10]) {
        Ok(i) => i,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let icon_red = match build_tray_icon([255, 69, 58], [255, 255, 255]) {
        Ok(i) => i,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let icon_gray = match build_tray_icon([124, 124, 132], [210, 210, 216]) {
        Ok(i) => i,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let item_status = MenuItem::with_id("status", "LightingArrs: 深度休眠中 (0/2)", false, None);
    let item_open = MenuItem::with_id("open_ui", "⚡ 打开 LightingArrs 影院控制台", true, None);
    let item_start = MenuItem::with_id("start_all", "▶ 唤醒全部引擎", true, None);
    let item_stop = MenuItem::with_id("stop_all", "☾ 全部休眠停服", true, None);

    let web_prowlarr = MenuItem::with_id("web_prowlarr", "Prowlarr 索引器", true, None);
    let web_qb = MenuItem::with_id("web_qbittorrent", "qBittorrent 下载器", true, None);
    let web_plex = MenuItem::with_id("web_plex", "Plex 本地影院", true, None);

    let web_submenu = match Submenu::with_items(
        "直达底层 WebUI",
        true,
        &[&web_prowlarr, &web_qb, &web_plex],
    ) {
        Ok(s) => s,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("Failed to build WebUI submenu: {e}")));
            return;
        }
    };

    let item_autostart = CheckMenuItem::with_id(
        "toggle_autostart",
        "开机静默自启",
        true,
        initial_autostart,
        None,
    );
    let item_open_dir = MenuItem::with_id("open_dir", "打开引擎目录", true, None);
    let item_quit = MenuItem::with_id("quit_all", "退出 LightingArrs（优雅停服）", true, None);

    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    let sep3 = PredefinedMenuItem::separator();
    let sep4 = PredefinedMenuItem::separator();

    let menu = match Menu::with_items(&[
        &item_status,
        &item_open,
        &sep1,
        &item_start,
        &item_stop,
        &sep2,
        &web_submenu,
        &sep3,
        &item_autostart,
        &item_open_dir,
        &sep4,
        &item_quit,
    ]) {
        Ok(m) => m,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("Failed to build tray menu: {e}")));
            return;
        }
    };

    let cmd_tx_icon = cmd_tx.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => {
            let _ = cmd_tx_icon.send(TrayCommand::OpenUi);
        }
        _ => {}
    }));

    let cmd_tx_menu = cmd_tx;
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let id = event.id().as_ref();
        let cmd = match id {
            "open_ui" => Some(TrayCommand::OpenUi),
            "start_all" => Some(TrayCommand::StartAll),
            "stop_all" => Some(TrayCommand::StopAll),
            "toggle_autostart" => Some(TrayCommand::ToggleAutostart),
            "open_dir" => Some(TrayCommand::OpenInstallDir),
            "quit_all" => Some(TrayCommand::QuitApp),
            other if other.starts_with("web_") => Some(TrayCommand::OpenWebUi(
                other.trim_start_matches("web_").to_string(),
            )),
            _ => None,
        };
        if let Some(c) = cmd {
            let _ = cmd_tx_menu.send(c);
        }
    })));

    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("LightingArrs: 深度休眠待机 (点击打开控制台)")
        .with_icon(icon_gray.clone())
        .with_menu_on_left_click(false)
        .build()
    {
        Ok(t) => t,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("Failed to build TrayIcon: {e}")));
            return;
        }
    };

    let _ = ready_tx.send(Ok(tid));
    let mut last_visual = TrayVisualState::Gray;

    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, TranslateMessage, MSG,
        };

        let mut msg = MSG::default();
        loop {
            let res = GetMessageW(&mut msg, HWND::default(), 0, 0).0;
            if res <= 0 {
                break;
            }
            if msg.message == WM_TRAY_UPDATE {
                let mut should_exit = false;
                while let Ok(upd) = update_rx.try_recv() {
                    match upd {
                        TrayUpdate::Statuses(statuses) => {
                            let (visual, label, tooltip) = summarize_statuses(&statuses);
                            item_status.set_text(&label);
                            if let Err(e) = tray.set_tooltip(Some(&tooltip)) {
                                warn!(error = %e, "failed to update tray tooltip");
                            }
                            if visual != last_visual {
                                let icon = match visual {
                                    TrayVisualState::Green => icon_green.clone(),
                                    TrayVisualState::Amber => icon_amber.clone(),
                                    TrayVisualState::Red => icon_red.clone(),
                                    TrayVisualState::Gray => icon_gray.clone(),
                                };
                                if let Err(e) = tray.set_icon(Some(icon)) {
                                    warn!(error = %e, "failed to update tray icon");
                                }
                                last_visual = visual;
                            }
                        }
                        TrayUpdate::Autostart(checked) => {
                            item_autostart.set_checked(checked);
                        }
                        TrayUpdate::Shutdown => {
                            should_exit = true;
                        }
                    }
                }
                if should_exit {
                    break;
                }
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    drop(tray);
}

fn summarize_statuses(statuses: &[ServiceStatus]) -> (TrayVisualState, String, String) {
    let total = statuses.len();
    let running = statuses
        .iter()
        .filter(|s| matches!(s.state, ServiceState::Running))
        .count();
    let crashed = statuses
        .iter()
        .filter(|s| matches!(s.state, ServiceState::Crashed { .. }))
        .count();
    let active_any = statuses
        .iter()
        .any(|s| !matches!(s.state, ServiceState::Stopped | ServiceState::Sleeping));

    if crashed > 0 {
        (
            TrayVisualState::Red,
            format!("LightingArrs: 引擎异常 ({running}/{total})"),
            format!("LightingArrs: 引擎异常 ({running}/{total})"),
        )
    } else if total > 0 && running == total {
        (
            TrayVisualState::Green,
            format!("LightingArrs: 全速运行 ({running}/{total})"),
            format!("LightingArrs: 运行中 ({running}/{total})"),
        )
    } else if active_any {
        (
            TrayVisualState::Amber,
            format!("LightingArrs: 按需运行 ({running}/{total})"),
            format!("LightingArrs: 按需运行 ({running}/{total})"),
        )
    } else {
        (
            TrayVisualState::Gray,
            format!("LightingArrs: 深度休眠待机 (0/{total})"),
            "LightingArrs: 深度休眠待机 (点击打开控制台)".to_string(),
        )
    }
}
