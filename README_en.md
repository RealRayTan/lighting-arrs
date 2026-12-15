# mediastack-win

**Zero-Docker, single-folder portable Windows `*Arr` home-theater automation stack**

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)
[![Platform: Windows 10/11](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6.svg)](#requirements)

**English** | [简体中文](./README.md) | [Roadmap (V1 → V2 Tauri + Rust)](./ROADMAP.md) | [Architecture](./docs/architecture.md)

---

## Why `mediastack-win`?

Running the `*Arr` media automation suite (`Prowlarr + Radarr + Sonarr + Bazarr + qBittorrent`) on a Windows desktop or HTPC via Docker Desktop + WSL2 typically consumes 2+ GB of idle RAM, breaks cross-filesystem hardlinks, and makes physical NIC binding around TUN proxies painful.

`mediastack-win` V1 packages the entire stack into a **single portable directory** with zero Docker, zero global Python pollution, and zero `C:\` clutter. One PowerShell command downloads official Windows x64 portable binaries, wires the REST APIs together, tunes qBittorrent for high-throughput home broadband, and installs a silent Windows system tray controller.

---

## Highlights (V1)

- **Single-Folder Portable Layout**: All binaries, configs, logs, and download caches live strictly inside `<InstallDir>` (e.g., `D:\MediaStack`). The uninstaller removes only `<InstallDir>` and never touches your media libraries or standalone Plex server.
- **Zero Docker & Isolated Python**: Downloads official Windows x64 portable archives directly from upstream releases; `Bazarr` runs on an isolated `astral-sh/python-build-standalone` CPython 3.12 runtime.
- **Automated REST API Wiring**: Configures qBittorrent categories, enables NTFS hardlinks and root folders in Radarr/Sonarr, registers Prowlarr Full Sync, and locks local authentication to loopback (`127.0.0.1`).
- **Home Broadband & Proxy-Aware Network Tuning**:
  - Auto-detects the primary physical NIC (skipping Wintun/Mihomo/Clash/WireGuard/Hyper-V adapters) and binds qBittorrent directly to it.
  - Enforces **TCP-only** mode (`bittorrent_protocol = 1`) to avoid ISP UDP/μTP QoS throttling.
  - Applies configurable upload capping (default `500 KiB/s`) + quick seed-stop guardrails.
  - Defaults qBittorrent WebUI to port `8088` with automatic free-port probing (avoiding `8080` conflicts).
- **Instant Same-Volume NTFS Hardlinks**: Zero duplicate disk usage when `<InstallDir>\downloads` and `<MoviesDir>` / `<TvDir>` share the same NTFS volume.
- **Optional LG OLED C5 + Kodi PM4K Audio/Video Profile**: `-TvProfile lg-c5` imports Radarr Custom Formats favoring **Dolby Vision + TrueHD Atmos / 7.1** while penalizing pure-DTS-only releases (with hybrid Dolby track protection).
- **Native System Tray & Offline Dashboard**: WinForms system tray with live green/amber/gray status icon, silent autostart toggle (`LaunchTray.vbs`), and a zero-CDN offline `dashboard.html`.

---

## Requirements

- Windows 10 / Windows 11 x64
- Built-in Windows PowerShell 5.1+, `curl.exe`, and `tar.exe`
- Keep `<InstallDir>`, `<MoviesDir>`, and `<TvDir>` on the **same NTFS volume** for instant hardlink imports.

---

## Quick Start

```powershell
git clone https://github.com/RealRayTan/mediastack-win.git
cd mediastack-win

powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\install-stack.ps1 `
  -InstallDir "D:\MediaStack" `
  -MoviesDir "D:\Movies" `
  -TvDir "D:\TV" `
  -QbPort 8088 `
  -UploadLimitKB 500 `
  -TvProfile lg-c5
```

Optional flags:
- `-ProxyUrl "http://127.0.0.1:7890"` — Use an HTTP proxy for downloads and `*Arr` API requests (see [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml)).
- `-SkipBazarr` — Skip Bazarr and isolated Python installation.
- `-DisableAutoStart` — Do not register `MediaStackTray` under `HKCU\...\Run`.

After installation:
1. Click the system tray icon to open `dashboard.html`.
2. Open **Prowlarr (`http://127.0.0.1:9696`)** and add your own indexers (no indexers or site URLs are bundled).
3. If Bazarr is enabled, link Radarr/Sonarr API keys in `http://127.0.0.1:6767` (`Settings → Radarr / Sonarr`).

To uninstall cleanly (preserving Movies, TV, and Plex):
```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File "D:\MediaStack\scripts\uninstall-stack.ps1"
```

---

## Roadmap (V1 → V2 Tauri v2 + Rust Desktop App)

V2 will replace the PowerShell tray/scripts with a lightweight native **Tauri v2 (Rust) + WebView2** unified desktop application:
- **~12 MB idle tray RAM** via Destroy-WebView-on-Close architecture
- **Win32 Job Object** process supervision (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) for zero orphan processes
- **Idle Lazy-Sleep** for low-frequency services with <2s on-demand wake
- **Unified Setup Wizard, NIC/Hardlink Diagnostics & Aggregated Control Deck**

See the full engineering blueprint in **[ROADMAP.md](./ROADMAP.md)** and **[docs/architecture.md](./docs/architecture.md)**.

---

## Disclaimer

This repository provides open-source orchestration scripts, network tuning templates, and a local tray controller for self-hosted media libraries. It does **not** include copyrighted media, torrent site URLs, preconfigured indexers, or anti-bot/CAPTCHA bypass tools. Users are solely responsible for complying with applicable laws.

## License

[MIT License](./LICENSE) © 2026 RealRayTan
