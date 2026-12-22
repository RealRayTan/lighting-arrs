<p align="center">
  <img src="./crates/lighting-arrs/assets/icons/icon-256.png" width="88" height="88" alt="LightingArrs Logo" />
</p>

<h1 align="center">LightingArrs</h1>

<p align="center">
  <strong>Windows 轻量本地媒体控制台 · 内置纯 Rust BT 引擎</strong>
</p>

<p align="center">
  <a href="https://github.com/RealRayTan/lighting-arrs/releases"><img src="https://img.shields.io/badge/Release-v1.2.0-ffffff?style=flat-square" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Embedded-librqbit%20%2B%20MSE%2FPE-30d158?style=flat-square" alt="Embedded Rust BT Engine" />
  <img src="https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square" alt="Windows" />
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="MIT License" /></a>
</p>

---

## 这是什么？

`LightingArrs` 是一个纯 Rust 编写的 Windows 单文件本地媒体控制台（无需 Docker，不套 Electron / WebView2，闲置后台仅约 **20 MB** 内存）。

它用一个仿 Apple TV 风格的暗色网页界面，把 **TMDB 影视库浏览**、本机 **Prowlarr** 聚合检索、**内置纯 Rust BT 下载引擎（`librqbit`）** 与 **Jellyfin / Plex / Kodi** 自动入库整合到同一个入口，开箱即用，无需再单独安装或弹出 `qBittorrent` 客户端（仍保留便携版 qBittorrent 作为设置中的可选备选引擎）。

## 核心特性

- **内置纯 Rust BT 引擎（默认 `embeddedRqbit`，零外部下载进程）**
  - 内置深度调优的 `librqbit` 内核：支持 **MSE/PE 协议加密（Apache-2.0）**、Windows 双层物理网卡直连绑定（防 Mihomo / Clash TUN 代理回环）、Choke 状态机防死锁与高并发请求窗口，千兆家宽实测可稳定跑满 **70+ MB/s**。
  - **DoH 直连 IP Tracker 自动注入**：启动与推送磁力时，自动通过阿里 / 腾讯 DoH 将 30+ 全球 / 亚洲 / IPv6 公共 UDP Tracker 与 DHT 引导节点解析为真实 IPv4 / IPv6，在开启 Mihomo TUN（Fake-IP）时依然零超时直连。
  - **防 PCDN 与自动入库**：默认上传限速 `2048 KB/s (2M)`（底部状态栏支持 `500K / 1M / 2M / 3M / 不限` 一键热切），完播自动停种并按分类原子移动至电影 / 剧集库，可选触发 Jellyfin 媒体库刷新。
- **一体化 4K 检索与国内火种并发探针**
  - 后端单次合流完成「Prowlarr 聚合检索 → 跨站 `info_hash` 去重 → 全并发 BEP 15 实时验活与国内三大运营商 IPv6 节点探测（前 16 条高画质候选，硬截止 `1.65s`）→ 5 分钟内存缓存（二次打开 `< 5 ms` 秒出）」。
  - 排序采用透明的 **4K 统一大档 + 国内火种优先** 模型：死种自动沉底，4K 大档内优先展示实测含中国移动 / 联通 / 电信 IPv6 高速节点的片源，其次按 `REMUX / UHD BluRay / DV / HDR / 音轨 / 实时活种数` 排序；保留 `纯 DTS` 标识与一键「隐藏纯 DTS」筛选。
- **下载队列 2.0 与无断层暗色交互**
  - 实时 **Tablo 速率脉冲图**、引擎网络与磁盘余量健康诊断徽章、可展开的任务详情抽屉（`Peers` / `Trackers` / `文件选择性勾选` / `96 格分片热力图`）以及全局 `/` 快捷命令面板。
  - 检索加载采用等高微光骨架屏（Skeleton）并在终版数据就绪后单次柔和淡入，静态资源自带 `Cache-Control: no-cache`，覆盖新版 EXE 刷新即生效。

## 快速开始

1. 前往 [Releases](https://github.com/RealRayTan/lighting-arrs/releases) 或 GitHub Actions 构建产物下载 `lighting-arrs.exe`，放到任意目录（如 `D:\LightingArrs`）双击运行（升级时直接退出旧进程并覆盖 `lighting-arrs.exe` 即可，配置文件 `lighting-arrs.json` 会自动保留）。
2. 浏览器会自动打开 `http://127.0.0.1:7860`。点击左上角展开侧边栏：
   - 进入 **设置**，填入你自己的 **TMDB API Key**（支持 v3 Key / v4 Bearer Token），配置电影与剧集入库目录、绑定物理网卡以及可选的 Jellyfin API Key；
   - 如尚未初始化本地索引器，可在 **引擎休眠** 页一键初始化便携版 `Prowlarr`；
   - 若电脑开启了 Mihomo / Clash TUN 代理，可参考 [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml) 配置分流规则。

## 本地校验与 CI 质量门禁

仓库 CI（[.github/workflows/main.yml](./.github/workflows/main.yml)）在每次推送与 PR 时自动执行：

```bash
# 1. 前端语法、DOM ID 与 UI 契约校验
node scripts/check-web.mjs

# 2. Rust 格式、Clippy 零警告、全工作区单测与 Mock 集成测试
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. 内置 librqbit MSE/PE 加密握手专项测试
cargo test --manifest-path crates/librqbit/Cargo.toml --lib mse
```

## 文档与架构

- [docs/embedded-engine-architecture.md](./docs/embedded-engine-architecture.md)：内置 `librqbit` 引擎、自动入库与媒体库联动架构说明
- [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml)：Mihomo / Clash Meta 进程分流规则示例

## 免责声明

本项目仅是一个面向个人自建媒体库的开源本地管理工具与前端控制界面，**不包含、不内置、也不分发任何版权内容或第三方索引站地址**。请自行确保所接入的本地服务与管理的媒体内容符合当地法律法规。

## License

[MIT License](./LICENSE)
