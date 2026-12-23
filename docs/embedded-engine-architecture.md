# LightingArrs 内置 BT 引擎演进架构文档（后端参考）

> **实现状态**：本文档中规划的 Phase 0–4（`DownloadBackend` 抽象、内置 `librqbit` v9.1.0 + MSE/PE 加密、物理网卡绑定、完播原子入库与 Jellyfin 刷新）均已落地并合入 `main`，保留本文档作为 Rust 后端架构参考；前端 Liquid Glass v2.0 设计见 [../design.md](../design.md)。

> **核心策略**：不直接引入或 fork GPL-3.0 的 BoltTorrent 整体代码，而是**只吸收其最核心的 20% 架构精华**——基于上游 **Apache-2.0 协议的 `librqbit` v9.1.0**（自带物理网卡绑定 `bind_device_name`、速率限制 `ratelimits` 与 JSON 持久化），在 `lighting-arrs-core` 中构建可插拔的内置下载引擎。
>
> 既彻底干掉外置 `qBittorrent` + `7zr.exe` 解包依赖、保住仓库的 **MIT 许可证**，又深度适配 **Windows Jellyfin Server + 电视端原生 Jellyfin 客户端** 的完整直出观影链路。

---

## 1. BoltTorrent 拆解结论：20% 精华 vs 80% 裁剪

对 `Piwqust/BoltTorrent` 全仓（618 个 `.rs` 文件，约 13.1 MB 源码）逐 crate 审计后的取舍边界：

| 来源模块 | 原仓占比 | 协议 | 在 LightingArrs 中的去留 |
| :--- | :---: | :--- | :--- |
| `librqbit` 核心栈（`librqbit` / `dht` / `tracker_comms` / `dualstack_sockets` / `bencode` / `upnp`） | ~16% | **Apache-2.0** | **✅ 直接采用上游 crates.io 依赖**（MIT 兼容，自带物理网卡绑定、限速、断点持久化） |
| `bolttorrent_core`（会话编排、分类落盘、完成即停思路） | ~17% | GPL-3.0 | **⚠️ 仅借鉴设计思路，自研精简版（约 400–500 行）**，不复制 GPL 代码 |
| `bolttorrent_services`（qB WebAPI v2 模拟、RSS、Python 插件、邮件、DynDNS） | ~13% | GPL-3.0 | **❌ 全量砍掉**（已有 Prowlarr + Axum） |
| `bolttorrent_desktop`（255 文件 GPUI 界面、双外观、64 个成就奖杯） | ~51% | GPL-3.0 | **❌ 全量砍掉**（保留现有单文件 Apple TV WebUI；远期可独立评估 NSH 原生壳） |
| `bolttorrent_setup` / `winint` / `i2p_sam` | ~5% | GPL-3.0 | **❌ 全量砍掉** |

---

## 2. 目标总体架构

架构的核心演进是将下载能力从**“外置进程监管 + 直接调 qB HTTP API”**，升级为**“统一 `DownloadBackend` 接口 + 双后端平滑切换 + Jellyfin 原子入库闭环”**，同时保持展示层与核心业务彻底解耦：

```mermaid
flowchart TD
    subgraph UI["展示层（可独立演进）"]
        Web["单文件 Apple TV WebUI\n(HTML/CSS/JS · 0 显存 · 局域网可访)"]
        Nsh["远期可选：NSH 原生桌面壳\n(Direct2D + Win11 Mica)"]
    end

    subgraph Server["lighting-arrs 本地服务层 (Axum)"]
        Api["REST API + SSE 日志\n/api/search · /api/qb/* · /api/network/*"]
    end

    subgraph Core["lighting-arrs-core 核心引擎层"]
        Prowlarr["Prowlarr 聚合搜索\n(arr_bridge.rs · 磁力归一化 + 代理解析)"]
        Tuner["物理网卡探测与防 TUN 绑定\n(net_tuner.rs)"]
        Trait["统一抽象 trait: DownloadBackend\n(snapshot / add / pause / delete / bind_nic / sleep)"]
        Embedded["内置引擎：EmbeddedRqbitBackend\n(librqbit 9.1 · 零外部 EXE · 按需启停)"]
        Legacy["兼容引擎：QbittorrentBackend\n(外置 Sidecar · 平滑过渡/回退)"]
        Importer["完成入库与 Jellyfin 联动\n(临时隔离区 → 原子移动 → Library/Refresh)"]
    end

    Web --> Api
    Nsh -.->|"远期可选接入"| Api
    Api --> Prowlarr
    Api --> Tuner
    Api --> Trait
    Prowlarr -->|"AddSource (磁力 / .torrent 字节流)"| Trait
    Tuner -->|"FriendlyName / GUID"| Trait
    Trait --> Embedded
    Trait --> Legacy
    Embedded -->|"未完成先落 incomplete"| Importer
    Importer -->|"100% 校验后原子移入"| Disk["movies_dir / tv_dir"]
    Importer -.->|"POST /Library/Refresh"| Jellyfin["Windows Jellyfin Server → 电视原生客户端"]
    Legacy -->|"HTTP WebAPI v2"| QbExe["外置 qbittorrent.exe"]
```

### 关键架构决策

1. **双后端并存，平滑切换**：
   利用现有 [`download_engine/mod.rs`](../crates/lighting-arrs-core/src/download_engine/mod.rs) 已预留的 `DownloadEngineKind` 枚举，新增 `EmbeddedRqbit`，保留 `Qbittorrent`。设置页可随时切回 qB，零迁移风险。
2. **面向 Jellyfin Server + 电视原生客户端的黄金闭环**：
   - 不强做 Jellyfin `.strm` 边下边播（避免 `ffprobe` 探针超时、HDR/杜比视界与音轨识别残缺、电视原生端 Seek 触发转码以及下完后出现重复条目）。
   - 改为：**临时区隔离下载（`downloads/incomplete`）→ 100% 校验完成自动停种 → 原子移入 `movies_dir` / `tv_dir` → 自动调用 Jellyfin `POST /Library/Refresh`**，保证电视原生客户端 100% Direct Play（4K DV + TrueHD Atmos）。
3. **内置引擎保留“按需唤醒 + 闲置休眠”**：
   - 无下载任务且超过 `idle_sleep_mins` 后，调用 `Session::stop()` 释放全部 socket、DHT 与文件句柄并将 `Arc<Session>` 置为 `None`，进程内存回落至纯守护态。
   - 触发下载或打开队列且存在未完成任务时，毫秒级重新挂载 `Session` 并从 JSON 恢复状态。

---

## 3. 核心模块设计与现役代码映射

### 3.1 统一后端 Trait 设计

在 `crates/lighting-arrs-core/src/download_engine/mod.rs` 中新增 `AddSource` 与 `DownloadBackend`：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadEngineKind {
    #[default]
    Qbittorrent,
    EmbeddedRqbit,
}

#[derive(Debug, Clone)]
pub enum AddSource {
    Magnet(String),
    TorrentBytes(Vec<u8>),
    HttpUrl(String),
}

#[async_trait]
pub trait DownloadBackend: Send + Sync {
    fn kind(&self) -> DownloadEngineKind;

    /// 查询当前队列与上下行速率快照（直接复用前端 DownloadDeckSnapshot 契约）
    async fn snapshot(&self, cfg: &LightingConfig) -> DownloadDeckSnapshot;

    /// 添加任务到指定分类（"movies" / "tv"）
    async fn add_task(
        &self,
        cfg: &LightingConfig,
        source: AddSource,
        title: &str,
        category: &str,
    ) -> Result<String, String>;

    /// 暂停或恢复单个任务或全部任务（hashes == "all"）
    async fn set_paused(
        &self,
        cfg: &LightingConfig,
        hashes: &str,
        paused: bool,
    ) -> Result<(), String>;

    /// 移除任务（可选是否连带删除磁盘文件）
    async fn delete_task(
        &self,
        cfg: &LightingConfig,
        hash: &str,
        delete_files: bool,
    ) -> Result<(), String>;

    /// 应用全局上传限速（KB/s，防 PCDN）
    async fn apply_upload_limit(&self, cfg: &LightingConfig) -> Result<(), String>;

    /// 绑定物理网卡（防 Clash / Mihomo TUN 代理泄漏）
    async fn bind_interface(
        &self,
        cfg: &LightingConfig,
        adapter: &NetworkAdapterInfo,
    ) -> Result<String, String>;

    /// 闲置休眠：优雅停止会话/进程并释放资源
    async fn sleep(&self, cfg: &LightingConfig) -> Result<(), String>;
}
```

### 3.2 内置引擎 (`embedded_rqbit.rs`) 关键能力映射

| 功能点 | 现有 qBittorrent 做法 | 内置 `librqbit 9.1` 对应实现 |
| :--- | :--- | :--- |
| **便携持久化与断点续传** | `apps/qbittorrent/profile/.../BT_backup` | `SessionOptions { persistence: Some(SessionPersistenceConfig::Json { folder: Some(config_dir.join("rqbit")) }) }` |
| **未完成隔离 + 分类落盘** | `TempPath` + `categories.json` | 下载阶段写入 `<downloads_dir>/incomplete/<hash>`；`meta.json` 记录 `info_hash -> category / target_dir`；100% 校验完成后停种并原子移入 `movies_dir` / `tv_dir` |
| **物理网卡防 TUN 泄漏** | 写 `qBittorrent.ini` `Session\Interface` (GUID) | `SessionOptions { bind_device_name: Some(adapter.friendly_name), .. }`（底层 `librqbit-dualstack-sockets` 在 Windows 自动调用 `IP_UNICAST_IF` 硬绑 socket） |
| **防 PCDN 上传限速** | `Session\GlobalMaxUploadRate` + `setPreferences` | `SessionOptions { ratelimits: LimitsConfig { upload_bps: NonZeroU32::new(kb * 1024), download_bps: None } }` |
| **下完即停（公网场景）** | `GlobalMaxRatio=0.05` + `GlobalMaxSeedingMinutes=1` | 后台监听 `ManagedTorrentHandle::stats()`，进入 `finished == true` 后自动调用 `session.pause(&handle)`，然后执行原子入库与 Jellyfin 刷新 |
| **磁盘 I/O 与大原盘** | 需额外修 `Session\DiskIOType=Posix` 防 mmap 膨胀 | `librqbit` 原生使用异步文件读写，**无 libtorrent mmap 内存膨胀问题**，无需 preflight 修复 |
| **Jellyfin 媒体库刷新** | 手动等 Jellyfin 定时扫描 | 新增可选配置 `jellyfin_api_key: String`，文件原子移入影库后调用 `POST http://127.0.0.1:{jellyfin_port}/Library/Refresh`（Header `X-Emby-Token`） |

### 3.3 涉及文件改动清单

| 文件 | 改动说明 |
| :--- | :--- |
| [`Cargo.toml`](../Cargo.toml) & [`crates/lighting-arrs-core/Cargo.toml`](../crates/lighting-arrs-core/Cargo.toml) | 引入 `librqbit = { version = "9.1", default-features = false, features = ["rustls"] }`（禁用内置 HTTP API / WebUI / Postgres 特性，严控单 EXE 体积）；按需对齐 `rust-version` |
| [`crates/lighting-arrs-core/src/state.rs`](../crates/lighting-arrs-core/src/state.rs) | `LightingConfig` 新增可选字段：`bound_nic: Option<String>`、`jellyfin_api_key: String`（均带 `#[serde(default)]` 向后兼容） |
| [`crates/lighting-arrs-core/src/download_engine/mod.rs`](../crates/lighting-arrs-core/src/download_engine/mod.rs) | 新增 `DownloadEngineKind::EmbeddedRqbit`、`AddSource` 与 `DownloadBackend` trait |
| `crates/lighting-arrs-core/src/download_engine/embedded_rqbit.rs` *(新增)* | `EmbeddedRqbitBackend` 实现：懒启动 `Session`、增删查停、限速、网卡硬绑、完成停种与原子移库、Jellyfin 刷新通知、闲置释放 |
| [`crates/lighting-arrs-core/src/download_engine/qbittorrent.rs`](../crates/lighting-arrs-core/src/download_engine/qbittorrent.rs) | 实现 `DownloadBackend`（包装现有 WebAPI v2 调用，保持兼容） |
| [`crates/lighting-arrs-core/src/arr_bridge.rs`](../crates/lighting-arrs-core/src/arr_bridge.rs) | 保留 Prowlarr 搜索、LG C5 评分与代理解析（输出 `AddSource`），下发动作委托给 `DownloadBackend::add_task` |
| [`crates/lighting-arrs-core/src/net_tuner.rs`](../crates/lighting-arrs-core/src/net_tuner.rs) | 网卡绑定持久化到 `lighting-arrs.json` (`bound_nic`)，按当前引擎分发到 `DownloadBackend::bind_interface` |
| [`crates/lighting-arrs-core/src/bootstrapper.rs`](../crates/lighting-arrs-core/src/bootstrapper.rs) & [`supervisor.rs`](../crates/lighting-arrs-core/src/supervisor.rs) | 内置引擎模式下跳过 `qbittorrent.exe` 与 `7zr.exe` 下载；接入内置引擎日志到现有 SSE `RingBuffer` |
| [`crates/lighting-arrs/src/server.rs`](../crates/lighting-arrs/src/server.rs) & [`crates/lighting-arrs/web/`](../crates/lighting-arrs/web) | 路由统一调用 `DownloadBackend`；设置页新增「下载引擎切换」与可选「Jellyfin API Key」 |

---

## 4. 分步构建路线图（在 Windows 真机按序施工）

> **交接建议**：本架构涉及 Windows 专属 API（Win32 网卡名匹配、Clash/Mihomo TUN 分流、NTFS 原子移动、本地 Jellyfin Server 联调），建议直接在目标 **Windows 电脑** 拉取本仓库并按下方 Phase 0 → Phase 4 逐步推进与验收。

```mermaid
flowchart LR
    P0["Phase 0\nWindows 环境准备\n与依赖裁剪验证"] --> P1["Phase 1\n抽离 DownloadBackend\n(纯重构 · 0 回归)"]
    P1 --> P2["Phase 2\n内置 librqbit MVP\n(下载/队列/断点/休眠)"]
    P2 --> P3["Phase 3\n反 TUN 网卡硬绑\n与防 PCDN 限速"]
    P3 --> P4["Phase 4\n原子移库 + Jellyfin\n自动刷新 + 精简初始化"]
    P4 -.-> P5["Phase 5 (远期可选)\nNSH 原生桌面壳\n独立评估"]
```

### Phase 0：Windows 开发环境与最小依赖验证
- **环境准备（一次性，约 5 分钟）**：
  1. 安装 Visual Studio Build Tools（勾选「使用 C++ 的桌面开发」MSVC 组件）；
  2. 安装 `rustup`（`stable-x86_64-pc-windows-msvc`）与组件 `rustfmt`、`clippy`；
  3. 克隆/拉取仓库并运行基准校验：
     ```powershell
     cargo fmt --all -- --check
     cargo clippy --workspace --all-targets -- -D warnings
     cargo test --workspace
     ```
- **依赖验证**：
  - 在实验分支引入 `librqbit = { version = "9.1", default-features = false, features = ["rustls"] }`，执行 `cargo build --release --bin lighting-arrs` 核对无冲突且单 EXE 体积受控（目标 10–14 MB）。

### Phase 1：抽离统一 `DownloadBackend` 接口（纯重构，零行为变更）
- **开发任务**：
  1. 在 `download_engine/mod.rs` 定义 `DownloadBackend` trait 与 `AddSource`；
  2. 把 `arr_bridge.rs` 与 `net_tuner.rs` 里对 qBittorrent HTTP 的直接调用收口至 `QbittorrentBackend`；
  3. `arr_bridge.rs` 保留 Prowlarr 搜片与 `resolve_download_url`（将 302 磁力 / `.torrent` 字节流 / 原 URL 转为 `AddSource`）；
  4. `server.rs` 持有统一的后端管理器，所有 `/api/qb/*` 路由透传至当前 `DownloadBackend`（保持前端 API 契约不变）。
- **验收标准**：
  - `cargo test --workspace` 与 `clippy -D warnings` 全绿；
  - 本机运行 `cargo run --bin lighting-arrs`，使用现役 qBittorrent 完整验证搜片、推送、暂停、删除、限速、网卡绑定与休眠，零行为回退。

### Phase 2：落地 `EmbeddedRqbitBackend` 核心下载闭环（MVP）
- **开发任务**：
  1. 新增 `crates/lighting-arrs-core/src/download_engine/embedded_rqbit.rs`；
  2. 实现懒启动 `Session`（配置 JSON 持久化目录 `<InstallDir>\config\rqbit`）；
  3. 实现 `AddSource::Magnet` 与 `AddSource::TorrentBytes` 直接注入 `librqbit::AddTorrent`（不落临时 `.torrent` 文件）；
  4. 下载中统一写入临时目录 `<downloads_dir>/incomplete/<hash>`，并在 `<InstallDir>\config\rqbit\meta.json` 记录 `hash -> { category, target_dir, moved }`；
  5. 将 `librqbit` 实时统计映射为 `DownloadDeckSnapshot` / `DownloadTask`，前端下载队列页直接生效；
  6. 接入闲置休眠逻辑：无活跃下载且超过 `idle_sleep_mins` 后调用 `sleep()` 释放 `Session`；
  7. 通过自定义 `tracing` 转发将关键下载事件写入现有 SSE 日志面板。
- **验收标准**：
  - 本机不启动 qBittorrent，仅凭 `lighting-arrs.exe` + Prowlarr 完成「搜片 → 下到电影/剧集 → 实时查看进度与速率 → 暂停/恢复 → 重启程序断点续传 → 删除任务与文件」全闭环。

### Phase 3：物理网卡防 TUN 绑定与防 PCDN 上传限速
- **开发任务**：
  1. `LightingConfig` 增加 `bound_nic: Option<String>`，由 `net_tuner.rs` 自动推荐并持久化物理网卡；
  2. 构建 `SessionOptions` 时传入 `bind_device_name`（绑定选定物理网卡）和 `ratelimits.upload_bps = upload_limit_kb * 1024`；
  3. 在 Windows 真机实测 `net_tuner.rs` 枚举出的中文/英文网卡名（如 `以太网` / `WLAN`）与 `librqbit-dualstack-sockets` `BindDevice::new_from_name` 的匹配规则，必要时做一次 adapter 列表对齐；
  4. 支持限速热更新与切换网卡时平滑重启 `Session`；
  5. 前端「设置」弹窗增加「下载引擎：内置轻量引擎 / 外置 qBittorrent」切换开关。
- **验收标准**：
  - 开启 Mihomo / Clash TUN 模式下下载 4K 蓝光原盘，确认代理面板无 BT 流量泄漏、上行速率严格不超过设定上限。

### Phase 4：Jellyfin 原子入库、自动刷新与精简初始化
- **开发任务**：
  1. **下载完成自动停种 + 原子入库**：
     - 后台监听任务达到 100% 完成态后自动 `pause`（公网资源不挂机做种）；
     - 将下载目录内容原子移入 `movies_dir` 或 `tv_dir`（同盘直接 `tokio::fs::rename` 秒级完成；若 `downloads_dir` 与媒体目录跨盘，自动降级为复制 + 校验 + 删除源目录，确保安全不丢文件）；
     - 标记 `meta.json` 中该任务 `moved = true`，避免重启重复搬运。
  2. **自动通知 Jellyfin 刷新媒体库**：
     - `LightingConfig` 增加可选字段 `jellyfin_api_key: String`（设置页提供可选输入框）；
     - 原子移入影库成功后，若已填 Key，异步调用 `POST http://127.0.0.1:{ports.jellyfin}/Library/Refresh`（Header `X-Emby-Token: <key>`，3 秒超时、失败仅记日志不阻断流程）。
  3. **精简初始化与引擎面板**：
     - 选中内置引擎时，`bootstrapper.rs` 一键初始化仅拉取 `Prowlarr`，跳过 `7zr.exe` 与 `qbittorrent.exe`；
     - 「引擎休眠」页直观展示「内置 BT 引擎（零外部进程）」状态（运行中 / 休眠释放）。
- **验收标准**：
  - 完整跑通：搜片 → 内置引擎下载 → 100% 自动停种并移入影库 → Jellyfin 自动刷出海报 → 电视端原生 Jellyfin 客户端秒开 Direct Play（4K DV + TrueHD Atmos）；
  - 提交推送至 GitHub `main`，通过 Actions 的 **Run workflow** 按钮一键产出正式版 Release。

### Phase 5（远期可选）：NSH 原生桌面壳接入评估
- 等 Phase 1–4 稳定运行且 `longbridge/nsh` 开源协议与 API 稳定后再评估；
- 得益于前 4 个阶段将所有业务彻底沉入 `lighting-arrs-core` 与本地 HTTP/SSE 服务，未来如需套原生桌面外壳（NSH Direct2D + Win11 Mica），核心引擎代码零重写。

---

## 5. 关键避坑清单

1. **严控 `librqbit` Features**：务必 `default-features = false`，禁止带入其内置 `http-api` / `webui` / `postgres`，避免依赖冲突和 EXE 体积暴涨。
2. **跨盘移动兼容性**：`std::fs::rename` 在 Windows 上不支持跨盘符（如 `D:\downloads` 移到 `E:\Movies` 会返回 `ERROR_NOT_SAME_DEVICE`）。实现原子入库时务必封装 `move_with_cross_device_fallback`（优先同盘 `rename`，跨盘自动安全拷贝后清理），同时在设置页提示“将下载目录与影库放在同一分区可秒级入库”。
3. **Windows 网卡名实测**：`qBittorrent.ini` 用 GUID，`librqbit` 用适配器名称，Phase 3 必须在中文 Windows 上用真实物理网卡与 Wintun 虚拟网卡做一次端到端实测验证。
4. **Rust MSRV**：接入 `librqbit 9.1` 后请将工作区 `rust-version` 与当前 stable 对齐，并与 `.github/workflows/main.yml` 的 `rustfmt` + `clippy -D warnings` 门禁保持一致。
5. **仅适用于公网 BT**：`librqbit` 不在 PT 私有站白名单内；保留 `QbittorrentBackend` 选项作为退路，默认内置引擎面向公网 4K 蓝光资源。
