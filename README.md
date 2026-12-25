<p align="center">
  <img src="./crates/lighting-arrs/assets/icons/icon-256.png" width="88" height="88" alt="LightingArrs Logo" />
</p>

<h1 align="center">LightingArrs</h1>

<p align="center">
  <strong>Windows 本地媒体检索与下载工具，内置 BT 引擎并支持媒体库自动入库</strong>
</p>

<p align="center">
  <a href="https://github.com/RealRayTan/lighting-arrs/releases"><img src="https://img.shields.io/badge/Release-v2.0.1-ffffff?style=flat-square" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Engine-librqbit%20%2B%20MSE%2FPE-30d158?style=flat-square" alt="Embedded BT Engine" />
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=flat-square" alt="Windows" />
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="MIT License" /></a>
</p>

---

## 这是什么？

`LightingArrs` 是一个用 Rust 编写的 Windows 单文件本地工具（无需 Docker，不依赖 Electron / WebView2，闲置后台内存约 20 MB）。

它将 **TMDB 影视浏览**、本机 **Prowlarr** 片源搜索、**内置 BT 下载引擎（`librqbit`）** 与 **Jellyfin / Plex / Kodi** 媒体库入库整合在同一个本地 Web 界面中，下载引擎与索引器均按需启动、闲置自动休眠。

---

## 界面预览

| 首页（深色） | 详情与片源搜索 |
| :---: | :---: |
| ![首页深色](./docs/screenshots/discover-dark.png) | ![详情与片源搜索](./docs/screenshots/detail-dark.png) |

| 下载队列 | 引擎（浅色） |
| :---: | :---: |
| ![下载队列](./docs/screenshots/downloads-dark.png) | ![引擎浅色](./docs/screenshots/engines-light.png) |

---

## 核心特性

- **本地界面与主题**
  - 支持深色 / 浅色 / 跟随系统三态切换，内置 `/`（或 `Ctrl/Cmd+K`）全局搜索与快捷命令面板。
  - 通过本地同源 `/api/tmdb/img/` 代理与内存缓存加载海报、剧照与厂牌片单，减少重复请求。
- **内置 BT 下载引擎（默认 `librqbit`，可选便携版 `qBittorrent`）**
  - 支持 MSE/PE 协议加密与 Windows 物理网卡绑定，可在开启 Mihomo / Clash TUN 代理时绕过虚拟网卡。
  - 启动与添加任务时通过 DoH 解析公共 Tracker 与 DHT 引导节点为真实 IPv4 / IPv6，兼容 Fake-IP 代理环境。
  - 支持全局上传限速（`500K / 1M / 2M / 3M / 不限` 热切换），下载完成后自动停种并移入电影或剧集目录，可选触发 Jellyfin 媒体库刷新。
- **片源搜索与队列检查**
  - 聚合 Prowlarr 索引结果并按 `info_hash` 去重，结合实时 Tracker 与节点探测对高画质和高活跃片源排序，同时缓存近期查询结果；支持「仅磁力」「仅 4K」「隐藏纯 DTS」筛选。
  - 下载队列提供速率趋势图、网络与磁盘余量检查，以及任务级的 `Peers / Trackers / 文件勾选 / 分片图` 详情抽屉。

---

## 快速开始

1. 前往 [Releases](https://github.com/RealRayTan/lighting-arrs/releases) 下载 `lighting-arrs.exe`，放到任意目录（如 `D:\LightingArrs`）双击运行；升级时退出旧进程直接覆盖即可，配置 `lighting-arrs.json` 会自动保留。
2. 浏览器打开 `http://127.0.0.1:7860`，展开左上角侧边栏：
   - 进入 **设置**，填写 **TMDB API Key**，配置电影/剧集目录与可选的 **Jellyfin API Key**；
   - 如尚未安装索引器，可在 **引擎** 页安装便携版 `Prowlarr` 并绑定物理网卡；
   - 若使用 Mihomo / Clash TUN 代理，可参考 [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml) 配置分流规则。

---

## 本地开发与校验

前端位于 `web-ui/`（React 19 + Tailwind CSS v4），构建后预压缩至 `crates/lighting-arrs/web-dist/*.gz` 并嵌入 Rust 单文件二进制（纯 Rust 环境可直接 `cargo build`，无需 Node 环境）：

```bash
# 0. 修改前端后构建并同步嵌入式产物到 crates/lighting-arrs/web-dist/
npm --prefix web-ui run build

# 1. 前端嵌入产物与 UI 契约校验
node scripts/check-web.mjs

# 2. Rust 格式、静态检查与测试
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. 内置 librqbit MSE/PE 加密握手测试
cargo test --manifest-path crates/librqbit/Cargo.toml --lib mse
```

---

## 文档与架构

- [design.md](./design.md)：界面架构、交互规范与缓存设计
- [docs/embedded-engine-architecture.md](./docs/embedded-engine-architecture.md)：内置 `librqbit` 引擎、自动入库与媒体库联动架构
- [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml)：Mihomo / Clash Meta 进程分流规则示例

---

## 免责声明

本项目仅是一个面向个人自建媒体库的开源本地管理工具与前端控制界面，**不包含、不内置、也不分发任何版权内容或第三方索引站地址**。请自行确保所接入的本地服务与管理的媒体内容符合当地法律法规。

## License

[MIT License](./LICENSE)
