# Roadmap — `mediastack-win`

> 本文档记录 `mediastack-win` 从 **V1（轻量便携脚本版）** 演进到 **V2（Tauri v2 + Rust 统一原生桌面应用）** 及 **V3** 的完整工程路线图，方便后续直接基于本仓库开启新会话推进 V2 开发。

---

## 版本演进总览

| 阶段 | 形态 | 核心定位 | 后台常驻内存（参考） | 状态 |
| :--- | :--- | :--- | :--- | :--- |
| **V1** | PowerShell + WinForms 托盘 + 离线 HTML 控制台 | 零 Docker、零编译、分钟级落地的便携编排方案 | ~35–45 MB（托盘）+ 5 个底层服务 | **已发布 (Current)** |
| **V2** | **Tauri v2 (Rust) + WebView2 原生桌面应用** | 单体安装包、Win32 Job Object 强守护、按需休眠、一体化图形界面 | **~12 MB**（关闭窗口销毁 WebView）+ 按需唤醒底层服务 | **规划中 (Next)** |
| **V3** | 生态扩展（LAN 移动端遥控 / 可插拔下载器 / 磁盘治理） | 面向家庭影院全场景的自动化与空间治理 | 按启用模块动态控制 | **远期探索** |

---

## V1 — 便携编排版（Current）

V1 的目标是用最简单、完全透明且零外部依赖的方式，把 Windows 原生 `*Arr` 生态跑通并沉淀真实踩坑经验：

- [x] 单目录便携部署（`<InstallDir>\apps / config / downloads / scripts`），零 Docker / WSL2 / 系统全局 Python 污染。
- [x] 一键下载官方 Windows x64 便携包并自动通过 REST API 串联 `qBittorrent + Prowlarr + Radarr + Sonarr + Bazarr`。
- [x] 中国家用宽带 & 代理环境专项调优：
  - 自动检测主物理网卡（避开 Wintun / Mihomo / Clash / WireGuard / Hyper-V 虚拟网卡）并绑定 qBittorrent。
  - 强制 TCP-only（关闭 μTP UDP 降速回退），突破移动宽带 UDP QoS 限速。
  - 全局上传限速（默认 `500 KiB/s`）+ 做种完结自动停种（PCDN 安全护栏）。
  - qBittorrent 端口自动避让（默认 `8088`，避开 `8080`）。
- [x] 原生 WinForms 系统托盘 + `LaunchTray.vbs` 无黑框静默开机自启 + 独立离线 `dashboard.html` 状态面板。
- [x] LG OLED C5 + Kodi PM4K 音画 Custom Formats 模板（Dolby Vision + TrueHD Atmos 加权，纯 DTS 扣分保护）。
- [x] 干净卸载脚本（严格保护电影库、剧集库与独立 Plex 服务）。

### V1 已知边界（正是 V2 要解决的核心痛点）

1. **多标签页割裂**：日常使用仍需在 `7878 / 8989 / 9696 / 6767 / 8088` 五个浏览器标签页间切换。
2. **进程孤儿风险**：PowerShell 脚本管理子进程无法使用 Win32 Job Object 硬绑定，若宿主机异常崩溃可能遗留孤儿进程。
3. **无闲置休眠**：5 个后台服务全天候常驻，即使几天不下载也会占着内存。
4. **首次配置门槛**：需要通过命令行参数指定路径与代理，缺少可视化引导向导与实时日志查看器。

---

## V2 — Tauri v2 + Rust 统一桌面应用（Next Milestone）

> **核心选型**：**Tauri v2 + Rust + Windows 原生 WebView2**（不使用 Electron，避免打包整套 Chromium 带来的 150 MB+ 安装包与 300 MB+ 内存开销）。
>
> **架构定位**：Tauri App 作为**统一控制平面（Control Plane）与原生外壳**，底层依然复用经过社区多年验证的官方 `*Arr` / `qBittorrent` 引擎（Sidecar 编排模式），不重复造协议轮子，把 Rust 的性能优势全部投入在**进程守护、网络调优、IPC 聚合与极低后台占用**上。

### 关键架构设计

#### 1. Destroy-WebView-on-Close 极低内存模式
- 关闭主窗口时直接**销毁 WebView2 实例**，仅保留 Rust 主进程与系统托盘常驻。
- 托盘常驻内存控制在 **~10–15 MB**；点击托盘图标时 200ms 内按需重建窗口。

#### 2. Win32 Job Object 进程强守护 (`supervisor.rs`)
- 基于 `windows` crate 调用 `CreateJobObjectW` 与 `SetInformationJobObject(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)`。
- 所有托管子进程（`qBittorrent`、`Prowlarr`、`Radarr`、`Sonarr`、`Bazarr`）全部纳入同一个 Job Object：主程序退出或崩溃时，操作系统内核保证**零僵尸进程残留**。
- 内置环形内存日志缓冲（Ring Buffer），在 UI 内直接查看任意服务的实时 stdout/stderr。

#### 3. 闲置按需休眠（Idle Lazy-Sleep）
- 下载队列为空且无用户操作超过阈值（如 15 分钟）时，自动优雅休眠低频服务（如 `Bazarr`、`Prowlarr`），将整套栈后台内存压到最低。
- 当用户在桌面端发起搜片、或新任务触发时，Rust 守护进程在 1–2 秒内自动冷唤醒并等待本地端口就绪。

#### 4. Rust 核心模块划分（`src-tauri/src/`）

```text
src-tauri/
├── Cargo.toml
├── tauri.conf.json
└── src/
    ├── main.rs               # 入口、单实例锁 (tauri-plugin-single-instance)
    ├── state.rs              # 全局运行时状态与配置持久化 (mediastack.json)
    ├── supervisor.rs         # Win32 Job Object 进程树管理、健康探针、按需休眠、日志流
    ├── bootstrapper.rs       # 异步下载/校验/解压官方便携包 (reqwest + zip + flate2 + tar)
    ├── net_tuner.rs          # Windows IP Helper 物理网卡探测、qB API 绑定、TCP-only/PCDN 限速
    ├── arr_bridge.rs         # 聚合 qBittorrent / Prowlarr / Radarr / Sonarr / Bazarr / Plex REST API
    ├── profiles.rs           # 电视音画预设（LG OLED C5 / Apple TV / 通用）一键同步 Custom Formats
    └── tray.rs               # 原生系统托盘、红/黄/绿动态图标与窗口按需重建
```

#### 5. 建议 Rust Crate 选型
- 框架：`tauri = "2"`, `tauri-plugin-single-instance`, `tauri-plugin-autostart`, `tauri-plugin-shell`, `tauri-plugin-notification`
- 异步与网络：`tokio`, `reqwest` (rustls-tls), `serde`, `serde_json`, `quick-xml`（解析 `*Arr` `config.xml` API Key）
- Windows 原生 API：`windows`（`Win32_System_JobObjects`, `Win32_NetworkManagement_IpHelper`）
- 解压与校验：`zip`, `flate2`, `tar`, `sha2`

#### 6. V2 分阶段实施里程碑

- **Phase 2.1 — Rust 外壳与进程守护 MVP**
  - 初始化 Tauri v2 工程，完整替代 V1 的 `MediaStackTray.ps1` + `start-stack.ps1` + `stop-stack.ps1`。
  - 实现 Win32 Job Object 守护、单实例互斥、动态托盘图标、Destroy-WebView-on-Close。
  - 实现兼容 V1 现有 `<InstallDir>` 目录与 `mediastack.json` 的无缝接管（老用户直接指向原目录即可升级）。

- **Phase 2.2 — 可视化安装向导与网络自检**
  - 用 `bootstrapper.rs` 替代 `install-stack.ps1`，提供带实时进度条、SHA-256 校验、代理探测的图形化 First-Run Wizard。
  - 集成 `net_tuner.rs`：可视化列出本机物理网卡 vs 虚拟 TUN 网卡，一键绑定 qBittorrent、配置 PCDN 限速与 NTFS 同盘硬链接检测（若下载目录与媒体库跨盘则给出高亮警告）。

- **Phase 2.3 — 一体化影音控制面板 (`arr_bridge.rs`)**
  - **总览页**：实时下载速度曲线、活跃任务进度、磁盘余量、服务健康状态。
  - **统一搜片入口**：聚合 Radarr / Sonarr / Prowlarr API，在单个界面内完成搜电影/追剧、挑选 4K Remux 源与一键下发下载（高级配置仍保留“在独立面板打开原版 WebUI”入口）。
  - **闲置按需休眠**：可配置的空闲自动暂停与按需唤醒策略。
  - **实时日志与诊断**：一键导出脱敏诊断包，检测索引器 TLS/代理连通性。

- **Phase 2.4 — 自动发布与更新**
  - GitHub Actions 自动构建 `mediastack-win-setup.exe` (NSIS) 与绿色单文件压缩包。
  - 集成 Tauri Updater 支持版本检查与底层 `*Arr` 便携包一键滚动升级。

---

## V3 — 远期生态扩展

- [ ] **可选局域网移动端遥控（内置轻量 `axum` HTTP 服务）**：在手机浏览器扫描二维码，躺在沙发上直接点片入库，默认关闭且仅限局域网 + PIN/Token 鉴权。
- [ ] **可插拔下载引擎**：除 qBittorrent（BT/PT）外，支持接入 **SABnzbd / NZBGet（Usenet）** 作为并行高速通道，共用同一套 `*Arr` 编排与硬链接管线。
- [ ] **智能空间治理**：类似 Maintainerr 的规则引擎，根据 Plex/Jellyfin 观看记录自动清理已看完且超过保留期的超大原盘文件（支持收藏白名单防误删）。
- [ ] **多媒体服务器适配**：除 Plex 外，自动发现并联动 **Jellyfin / Emby / Kodi** 刷新媒体库。

---

## 如何在新会话中直接启动 V2 开发？

打开本仓库作为工作区后，可以直接参考以下已有资产开始 Phase 2.1：

1. 本路线图：[ROADMAP.md](./ROADMAP.md)
2. 架构与调优细则：[docs/architecture.md](./docs/architecture.md)
3. V1 完整安装与 API 串联逻辑（所有 REST API endpoint 与字段映射已实测通过）：[scripts/install-stack.ps1](./scripts/install-stack.ps1)
4. qBittorrent 与 LG C5 预设模板：[templates/qbittorrent.ini.template](./templates/qbittorrent.ini.template)、[templates/custom-formats-lg-c5.json](./templates/custom-formats-lg-c5.json)
