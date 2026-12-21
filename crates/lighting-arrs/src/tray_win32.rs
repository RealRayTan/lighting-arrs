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

const BASE_TRAY_RGBA: &[u8] = include_bytes!("../assets/icons/tray-32.rgba");

/// Builds a 32x32 Win32 tray icon from the embedded Liquid Glass squircle artwork,
/// optionally compositing a crisp bottom-right status indicator dot.
fn build_tray_icon(status_dot_rgb: Option<[u8; 3]>) -> Result<Icon, String> {
    const W: u32 = 32;
    const H: u32 = 32;
    let mut rgba = BASE_TRAY_RGBA.to_vec();

    if let Some([dr, dg, db]) = status_dot_rgb {
        let cx = 25.0f32;
        let cy = 25.0f32;
        for y in 18..H {
            for x in 18..W {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                let idx = ((y * W + x) * 4) as usize;
                if dist <= 4.1 {
                    rgba[idx] = dr;
                    rgba[idx + 1] = dg;
                    rgba[idx + 2] = db;
                    rgba[idx + 3] = 255;
                } else if dist <= 5.8 {
                    rgba[idx] = 10;
                    rgba[idx + 1] = 10;
                    rgba[idx + 2] = 14;
                    rgba[idx + 3] = 240;
                }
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

    let icon_green = match build_tray_icon(Some([48, 209, 88])) {
        Ok(i) => i,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let icon_amber = match build_tray_icon(Some([255, 159, 10])) {
        Ok(i) => i,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let icon_red = match build_tray_icon(Some([255, 69, 58])) {
        Ok(i) => i,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let icon_gray = match build_tray_icon(None) {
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
    let web_media = MenuItem::with_id("web_media", "Jellyfin 本地影院", true, None);

    let web_submenu = match Submenu::with_items(
        "直达底层 WebUI",
        true,
        &[&web_prowlarr, &web_qb, &web_media],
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
    let sleeping = statuses
        .iter()
        .filter(|s| matches!(s.state, ServiceState::Sleeping))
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
    } else if sleeping > 0 {
        (
            TrayVisualState::Gray,
            format!("LightingArrs: 自动休眠中 (0/{total})"),
            "LightingArrs: 自动休眠中 (0 MB · 点击打开控制台)".to_string(),
        )
    } else {
        (
            TrayVisualState::Gray,
            format!("LightingArrs: 深度休眠待机 (0/{total})"),
            "LightingArrs: 深度休眠待机 (点击打开控制台)".to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lighting_arrs_core::ServiceId;

    fn mock_status(id: ServiceId, state: ServiceState) -> ServiceStatus {
        ServiceStatus {
            id,
            name: id.display_name().to_string(),
            enabled: true,
            port: 8088,
            state,
            pid: None,
            uptime_secs: None,
            restarts: 0,
            webui_url: "http://127.0.0.1:8088".to_string(),
        }
    }

    #[test]
    fn summarize_statuses_maps_all_tray_visual_states() {
        let all_running = vec![
            mock_status(ServiceId::Prowlarr, ServiceState::Running),
            mock_status(ServiceId::Qbittorrent, ServiceState::Running),
        ];
        assert_eq!(summarize_statuses(&all_running).0, TrayVisualState::Green);

        let partial = vec![
            mock_status(ServiceId::Prowlarr, ServiceState::Running),
            mock_status(ServiceId::Qbittorrent, ServiceState::Sleeping),
        ];
        assert_eq!(summarize_statuses(&partial).0, TrayVisualState::Amber);

        let crashed = vec![
            mock_status(ServiceId::Prowlarr, ServiceState::Running),
            mock_status(
                ServiceId::Qbittorrent,
                ServiceState::Crashed {
                    exit_code: Some(1),
                    restarts: 3,
                    next_retry_ms: None,
                },
            ),
        ];
        assert_eq!(summarize_statuses(&crashed).0, TrayVisualState::Red);

        let sleeping = vec![
            mock_status(ServiceId::Prowlarr, ServiceState::Sleeping),
            mock_status(ServiceId::Qbittorrent, ServiceState::Stopped),
        ];
        let (vis, label, _) = summarize_statuses(&sleeping);
        assert_eq!(vis, TrayVisualState::Gray);
        assert!(label.contains("自动休眠中"));
    }
}
