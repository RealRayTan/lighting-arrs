# mediastack-win

**零 Docker · 单目录便携 · Windows 原生 `*Arr` 家庭影院自动化栈**

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)
[![Platform: Windows 10/11](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6.svg)](#环境要求)

[English](./README_en.md) | **简体中文** | [路线图 (V1 → V2 Tauri + Rust)](./ROADMAP.md) | [架构说明](./docs/architecture.md)

---

## 为什么做 `mediastack-win`？

在 Windows 主力机 / HTPC 上搭建 `*Arr` 媒体自动化套件（`Prowlarr + Radarr + Sonarr + Bazarr + qBittorrent`），传统方案通常需要安装 Docker Desktop + WSL2，不仅常驻占用 2 GB+ 内存，还经常遇到跨虚拟文件系统硬链接失效、BT 流量误入代理 TUN 网卡限速、运营商 PCDN 上行风控以及多端口服务难以统一启停等痛点。

`mediastack-win` V1 将整套生态收敛到**单个便携目录**中，零 Docker、零全局 Python 污染、零 C 盘写入，通过一键 PowerShell 编排脚本完成下载、安装、API 自动串联与系统托盘托管，并与本机 Plex / Jellyfin / Kodi PM4K（如 LG OLED C5 无损直通播放）无缝衔接。

---

## 核心特性（V1）

- **单目录零污染便携部署**：所有程序、配置、日志、下载缓存全部落在指定 `<InstallDir>`（如 `D:\MediaStack`），卸载脚本仅清理该目录，**绝不触碰**你的电影/剧集库与独立 Plex 服务。
- **零 Docker / 零全局 Python**：全部拉取官方 Windows x64 便携包；`Bazarr` 自动搭配 `astral-sh/python-build-standalone` 隔离版 CPython 3.12。
- **开箱即用的 REST API 自动串联**：安装器自动完成 `qBittorrent` 分类创建、`Radarr / Sonarr` 根目录与硬链接开启、`Prowlarr` Full Sync 推送以及本地免密安全边界配置。
- **中国家用宽带 & 代理环境专项调优**：
  - 自动探测物理网卡并绑定 qBittorrent，绕过 Mihomo / Clash / WireGuard 等 TUN 虚拟网卡，跑满物理宽带且零代理流量消耗。
  - 预设 **TCP-only** 模式，绕开部分家用宽带对 UDP / μTP 的 QoS 降速。
  - 默认全局上传限速 `500 KiB/s` + 完结自动停种（可自定义 `-UploadLimitKB`），规避 PCDN 上行风险。
  - qBittorrent WebUI 默认使用 `8088` 并支持自动探测空闲端口，避让 `8080` 冲突。
- **NTFS 同盘硬链接入库**：下载目录与媒体库位于同一 NTFS 分区时，4K 蓝光 Remux 毫秒级瞬时入库，不占用双倍磁盘空间。
- **LG OLED C5 音画策略模板**：可选 `-TvProfile lg-c5` 一键导入 Radarr Custom Formats，优先匹配 **Dolby Vision + TrueHD Atmos / 7.1**，同时对纯 DTS 源自动降权（含双音轨保护）。
- **静默系统托盘 + 纯离线控制台**：内置 WinForms 系统托盘（绿/黄/灰动态状态灯、右键一键启停/重启/开机自启开关）与零外部依赖的 `dashboard.html` 控制面板。

---

## 架构一览

```mermaid
flowchart LR
    T["Windows 系统托盘 & dashboard.html"] --> P["Prowlarr :9696<br/>索引器中枢"]
    T --> R["Radarr :7878<br/>电影自动化"]
    T --> S["Sonarr :8989<br/>剧集自动化"]
    P -- "Full Sync" --> R
    P -- "Full Sync" --> S
    R & S -- "推送下载任务" --> QB["qBittorrent :8088<br/>物理网卡直连 / TCP-only / 上传限速"]
    QB --> DL["<InstallDir>\downloads\"]
    DL -. "NTFS 同盘硬链接" .-> LIB["<MoviesDir> / <TvDir>"]
    R & S --> BZ["Bazarr :6767<br/>自动字幕 (隔离 Python 3.12)"]
    BZ --> LIB
    LIB --> PX["Plex / Jellyfin / Kodi PM4K<br/>局域网无损 Direct Play"]
```

---

## 环境要求

- Windows 10 / Windows 11 x64
- Windows PowerShell 5.1+（系统自带）与 `curl.exe` / `tar.exe`（Windows 10 1803+ 系统自带）
- 建议将 `<InstallDir>` 与 `<MoviesDir>` / `<TvDir>` 放在**同一个 NTFS 分区**（如都在 `D:\`），以启用零空间占用的同盘硬链接。

---

## 快速开始

### 1. 克隆仓库

```powershell
git clone https://github.com/RealRayTan/mediastack-win.git
cd mediastack-win
```

### 2. 一键安装与自动串联

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\install-stack.ps1 `
  -InstallDir "D:\MediaStack" `
  -MoviesDir "D:\Movies" `
  -TvDir "D:\TV" `
  -QbPort 8088 `
  -UploadLimitKB 500 `
  -TvProfile lg-c5
```

> 如果下载 GitHub Release 或刮削元数据需要经过本地 HTTP 代理，可追加 `-ProxyUrl "http://127.0.0.1:7890"`；如暂不需要字幕组件，可追加 `-SkipBazarr`。

#### 安装参数说明

| 参数 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `-InstallDir` | `D:\MediaStack` | 便携套件安装根目录（程序、配置、下载目录均在此目录内） |
| `-MoviesDir` | `D:\Movies` | 电影媒体库目录（建议与 `-InstallDir` 同盘） |
| `-TvDir` | `D:\TV` | 剧集媒体库目录（建议与 `-InstallDir` 同盘） |
| `-QbPort` | `8088` | qBittorrent WebUI 偏好端口（若被占用会自动递增避让） |
| `-UploadLimitKB` | `500` | qBittorrent 全局上传限速（KiB/s），用于家用宽带防 PCDN 限速 |
| `-TvProfile` | `lg-c5` | 电视音画 Custom Formats 预设：`lg-c5` 或 `generic` |
| `-ProxyUrl` | `""` | 可选 HTTP 代理（用于安装下载及写入 Prowlarr/Radarr/Sonarr 代理配置） |
| `-DisableAutoStart` | 关 | 添加该开关则不写入当前用户开机自启注册表项 |
| `-SkipBazarr` | 关 | 跳过 Bazarr 与隔离 Python 运行时安装 |

### 3. 安装后的 2 分钟收尾

1. 左键点击右下角系统托盘图标，打开离线控制台 `dashboard.html`。
2. 打开 **Prowlarr (`http://127.0.0.1:9696`)**，按需添加你自己使用的合法索引器（本项目不内置任何索引站地址）。
3. 如安装了 **Bazarr (`http://127.0.0.1:6767`)**，在 WebUI 的 `Settings → Radarr / Sonarr` 中填入 API Key（位于 `<InstallDir>\config\radarr\config.xml` 与 `sonarr\config.xml`）即可开启自动字幕匹配。
4. 如使用 Mihomo / Clash 等代理客户端，建议参考 [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml) 将 `qbittorrent.exe` 保持 `DIRECT`，仅让轻量 `*Arr` API 请求走稳定代理节点。

### 4. 日常控制与干净卸载

- **系统托盘**：支持一键启动、全部停止、重启、快捷打开各服务 WebUI 及切换开机静默自启。
- **命令行启停**：
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File "D:\MediaStack\scripts\start-stack.ps1" -Wait
  powershell -NoProfile -ExecutionPolicy Bypass -File "D:\MediaStack\scripts\stop-stack.ps1"
  ```
- **一键卸载**（安全保留电影库、剧集库与 Plex）：
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File "D:\MediaStack\scripts\uninstall-stack.ps1"
  ```

---

## 目录结构

```text
mediastack-win/
├── scripts/
│   ├── install-stack.ps1          # 一键便携部署、网卡/宽带调优与 REST API 自动串联
│   ├── start-stack.ps1            # 幂等静默启动全部服务
│   ├── stop-stack.ps1             # 优雅退出 qBittorrent 并清理目录内托管进程
│   ├── MediaStackTray.ps1         # WinForms 系统托盘控制器（动态状态灯 + 菜单）
│   ├── LaunchTray.vbs             # 无黑框启动托盘脚本（开机自启入口）
│   └── uninstall-stack.ps1        # 仅清理 InstallDir 与自启项，严格保护媒体库
├── templates/
│   ├── dashboard.html             # 纯离线本地控制台（支持实时端口探测与深浅色主题）
│   ├── qbittorrent.ini.template   # qBittorrent 便携模式基础配置模板
│   └── custom-formats-lg-c5.json  # LG OLED C5 + Kodi PM4K 音画评分规则
├── docs/
│   ├── architecture.md            # 架构设计、硬链接机制与宽带调优深度说明
│   └── proxy-routing-example.yaml # Mihomo / Clash 分流示例（qB 直连 + *Arr 分流）
├── tests/
│   └── validate-repo.ps1          # PowerShell AST / UTF-8 BOM / JSON / JS / 脱敏校验脚本
├── ROADMAP.md                     # V1 → V2 (Tauri v2 + Rust 统一桌面 App) → V3 演进路线图
└── LICENSE                        # MIT License
```

---

## 演进路线图（V1 → V2 Tauri v2 + Rust）

V1 聚焦于用最透明的原生脚本快速落地。下一阶段 **V2** 将重构为基于 **Tauri v2 + Rust + WebView2** 的轻量统一桌面应用：

- **极低后台占用**：关闭主窗口即销毁 WebView，托盘常驻内存仅约 **~12 MB**。
- **Win32 Job Object 强守护**：内核级绑定所有子进程树，彻底杜绝僵尸/孤儿进程。
- **闲置按需休眠（Idle Lazy-Sleep）**：无任务时自动休眠低频服务，搜片或下载时 1–2 秒内冷唤醒。
- **一体化图形向导与聚合面板**：在单个原生窗口内完成安装向导、物理网卡检测、下载速率监控与统一搜片。

完整 Rust 模块拆分与里程碑规划请查看 👉 **[ROADMAP.md](./ROADMAP.md)**。

---

## 免责声明与合规说明

本项目仅提供面向合法自建媒体库的开源软件安装编排脚本、网络调优配置与本地系统托盘工具，**不包含、不分发任何影视版权内容、下载站点地址、索引器配置或反爬/验证码绕过组件**。用户应自行确保所管理的媒体文件与索引来源符合所在地法律法规。

## License

[MIT License](./LICENSE) © 2026 RealRayTan
