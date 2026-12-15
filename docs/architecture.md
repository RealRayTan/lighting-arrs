# Architecture & Engineering Notes

本文档说明 `mediastack-win` V1 的系统架构、关键 Windows 工程细节、家用宽带网络调优原理以及向 V2（Tauri v2 + Rust）演进的设计边界。

---

## 1. V1 系统数据流

```mermaid
flowchart LR
    U["用户 / 控制台<br/>dashboard.html"] --> R["Radarr :7878<br/>(电影)"]
    U --> S["Sonarr :8989<br/>(剧集)"]
    P["Prowlarr :9696<br/>(索引器中枢)"] -- "Full Sync" --> R
    P -- "Full Sync" --> S
    R -- "推送任务 (movies)" --> QB["qBittorrent :8088<br/>(物理网卡直连 + TCP-only)"]
    S -- "推送任务 (tv)" --> QB
    QB -- "下载完成" --> DL["<InstallDir>\downloads\"]
    DL -. "NTFS 同盘硬链接<br/>(0 双倍空间 / 瞬时入库)" .-> LIB["<MoviesDir> & <TvDir>"]
    R -- "联动" --> BZ["Bazarr :6767<br/>(隔离 CPython 3.12)"]
    S -- "联动" --> BZ
    BZ -- "写入简繁外挂字幕" --> LIB
    LIB --> PX["Plex / Jellyfin / Kodi<br/>(局域网无损 Direct Play)"]
```

---

## 2. 核心设计决策

### 2.1 单目录便携化（Zero Docker / Zero C: Pollution）
- Windows 桌面环境下运行 Docker Desktop 需要启用 WSL2 / Hyper-V 虚拟化，常驻即消耗 1.5–3 GB 内存，且存在跨 9P/virtiofs 文件系统 IO 性能损耗与 NTFS 硬链接失效问题。
- 本项目将 5 个官方 Windows 原生应用全部收敛在单个 `<InstallDir>` 目录内：
  - `qBittorrent` 通过创建 `apps\qbittorrent\profile\` 自动触发官方 **Portable Mode**，配置不写入 `%APPDATA%`。
  - `Prowlarr / Radarr / Sonarr` 使用 `-nobrowser -data=<InstallDir>\config\<app>` 参数隔离数据库与配置。
  - `Bazarr` 使用 `astral-sh/python-build-standalone` 独立 CPython 3.12 环境，不安装全局 Python、不修改系统 `PATH`。

> **已知版本细节**：`Bazarr v1.6+` 的命令行参数解析已移除 `--no-browser`，因此启动脚本严格使用 `bazarr.py --no-update -c <config>`。

### 2.2 NTFS 同盘硬链接机制（Hardlinks）
- 只要 `<InstallDir>\downloads\` 与 `<MoviesDir>` / `<TvDir>` 位于**同一个 NTFS 分区**（例如都在 `D:\`），Radarr / Sonarr 在下载完成后会调用 Windows NTFS 硬链接（`copyUsingHardlinks = true`）：
  - 入库耗时 **< 10ms**（即使 80 GB 4K 蓝光原盘也无需复制）。
  - 下载目录与规范重命名后的媒体库目录共享同一份物理扇区，**不占用双倍硬盘空间**。
  - 删除下载目录中的原始文件不会影响已入库的媒体文件，反之亦然。

### 2.3 家用宽带与代理共存调优（物理网卡直连 + TCP-only + PCDN 防护）
在启用系统代理 / TUN 虚拟网卡（如 Mihomo / Clash）的 Windows 环境中，BT 客户端常出现速度被压死在 1–3 MB/s 的问题，根因通常有两点：
1. **BT 流量误入 TUN 虚拟网卡**：大量 P2P 连接穿行虚拟网卡与代理核心，导致连接超时与速度骤降。
   - **解法**：`install-stack.ps1` 自动探测速率最高且处于 `Up` 状态的物理网卡（过滤 `Wintun / Tunnel / WireGuard / TAP / Hyper-V / Clash / Mihomo`），通过 qBittorrent API 强制绑定 `current_network_interface`，使所有大体积下载流量直走物理宽带，同时不消耗任何代理流量。
2. **国内家用宽带对 UDP / μTP 的 QoS 限速**：
   - **解法**：将 `bittorrent_protocol = 1`（TCP-only）、`limit_utp_rate = false`、`max_connec_per_torrent = 250`，避免 μTP 拥塞控制误判丢包而主动降速。
3. **PCDN 上行风控保护**：
   - 家用宽带长期跑满上传容易触发运营商限速或异常核查。默认预设上传上限 `500 KiB/s`（可通过 `-UploadLimitKB` 自定义），并在做种达到 `ratio >= 0.05` 或 `seeding_time >= 1 min` 后自动停种。

### 2.4 `*Arr` API 流量与大文件下载分流
- `Prowlarr / Radarr / Sonarr / Bazarr` 的元数据刮削（TMDB / TheTVDB）与索引查询均属于 **KB 级 HTTPS API 请求**；而真正消耗 GB 级带宽的下载动作发生在 `qBittorrent` 内。
- 推荐参考 [proxy-routing-example.yaml](./proxy-routing-example.yaml)：让 `*Arr` 进程走稳定直连或独立代理节点（避开容易导致 TLS SNI 证书校验报错 `RemoteCertificateNameMismatch` 的共享反代节点），同时让 `qbittorrent.exe` 始终走 `DIRECT` + 物理网卡绑定。

### 2.5 LG OLED C5 + Kodi PM4K 音画 Custom Formats 策略
部分新款电视（如 LG OLED C5）在内置播放器或 HDMI eARC 链路上对纯 DTS 音轨支持有限，而配合 Kodi PM4K 直通播放时优先选择 **Dolby Vision + TrueHD Atmos / 7.1** 可获得最佳兼容性与无损声画体验。

`templates/custom-formats-lg-c5.json` 提供了开箱即用的 Radarr Custom Formats（`-TvProfile lg-c5` 时自动导入）：

| Custom Format | 建议评分 | 匹配逻辑 |
| :--- | :---: | :--- |
| `Dolby Vision` | `+1500` | 匹配 `DV / DoVi / Dolby Vision` |
| `TrueHD Atmos / 7.1` | `+1500` | 匹配 `TrueHD` 无损音轨 |
| `DD+ Atmos / EAC3` | `+500` | 匹配 `DD+ / DDP / EAC3` |
| `Pure DTS Penalty (LG C5)` | `-1000` | 匹配 `DTS`，但通过 `negate: true` 排除同时包含 `TrueHD / Atmos / DDP / EAC3` 的双音轨资源，避免误杀高质量双轨原盘 |

### 2.6 端口与本地认证策略
- **端口避让**：`qBittorrent` 默认使用 `8088`（而非容易与 Steam 客户端等软件冲突的 `8080`），安装脚本还会调用 `IPGlobalProperties.GetActiveTcpListeners()` 自动递增避让已占用端口，并将最终端口写入 `<InstallDir>\mediastack.json`。
- **本地免密安全边界**：`Prowlarr / Radarr / Sonarr` 默认配置 `authenticationMethod = external`、`authenticationRequired = disabledForLocalAddresses`、`allowedHosts = localhost,127.0.0.1`，且 `qBittorrent` 开启 `AuthSubnetWhitelistEnabled=true` 仅对 `127.0.0.1/32` 免密，避免向局域网或公网暴露未鉴权接口。

---

## 3. V2 目标架构预览（Tauri v2 + Rust）

```mermaid
flowchart TB
    subgraph TauriApp["MediaStack Desktop (Tauri v2 + Rust)"]
        UI["WebView2 UI (关闭即销毁, 0 驻留)<br/>总览 / 统一搜片 / 队列 / 网卡向导 / 日志"]
        IPC["Tauri IPC Commands & Events"]
        SUP["supervisor.rs<br/>Win32 Job Object + Idle Lazy-Sleep"]
        BR["arr_bridge.rs<br/>统一聚合 REST 客户端"]
        NT["net_tuner.rs<br/>IP Helper 物理网卡检测 + qB 调优"]
        BS["bootstrapper.rs<br/>便携包下载 / 校验 / 升级"]
        TR["tray.rs<br/>原生系统托盘 (~12 MB 常驻)"]
    end

    UI <--> IPC
    IPC <--> SUP
    IPC <--> BR
    IPC <--> NT
    IPC <--> BS
    TR --> UI
    TR --> SUP

    subgraph JobObj["Win32 Job Object (KILL_ON_JOB_CLOSE)"]
        QB2["qBittorrent"]
        PR2["Prowlarr"]
        RD2["Radarr"]
        SN2["Sonarr"]
        BZ2["Bazarr"]
    end

    SUP ==> JobObj
    BR <--> JobObj
```

更多 V2 模块划分与里程碑请见 [ROADMAP.md](../ROADMAP.md)。
