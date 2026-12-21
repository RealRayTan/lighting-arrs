<p align="center">
  <img src="./crates/lighting-arrs/assets/icons/icon-256.png" width="88" height="88" alt="LightingArrs Logo" />
</p>

<h1 align="center">LightingArrs</h1>

<p align="center">
  <strong>Windows 轻量级自托管媒体控制台 &amp; 本地服务按需休眠编排器</strong>
</p>

<p align="center">
  <a href="https://github.com/RealRayTan/lighting-arrs/releases"><img src="https://img.shields.io/badge/Release-v1.1.0-ffffff?style=flat-square" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Single%20EXE-~4.6%20MB-30d158?style=flat-square" alt="Single EXE" />
  <img src="https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square" alt="Windows" />
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="MIT License" /></a>
</p>

---

## 这是什么？

`LightingArrs` 是一个用纯 Rust 编写的 Windows 单文件本地控制台（约 **4.6 MB**，零 Docker / 零 Electron / 零 WebView2）。它用一套 **Apple TV 液态玻璃风格的暗夜 WebUI**，将 **TMDB 影视元数据浏览**、**本地 Prowlarr 索引聚合与音画规格评分**、以及 **本地 qBittorrent 任务队列** 统一整合到同一个入口，并联动本地 **Jellyfin / Plex / Kodi** 媒体库。

## 核心特点

- **极致轻量与按需休眠**：基于 Win32 Job Object + IOCP 守护，平时后台仅常驻约 **2–12 MB** 内存（0 显存）；仅在检索或调度任务时自动冷唤醒 `Prowlarr` / `qBittorrent`，闲置后自动进入休眠状态释放内存。
- **开箱便携引导与网卡防护**：内置便携引擎一键部署向导（自动拉取并初始化 `Prowlarr`、`qBittorrent` 与 Posix DiskIO / 防 PCDN 限速配置），并基于 Windows IP Helper 自动识别物理宽带网卡与代理 TUN 虚拟网卡，支持一键绑定防 BT 漏流。
- **影院级流体动效体验**：双层预加载 Hero 叠化、卡片→详情共享元素变形、3D 指针轻视差、液态滑动导航药丸、边缘流光焦点与 SSE 实时日志流，零外部前端依赖。
- **家庭影院音画规格评分**：自动识别并高亮 `4K / REMUX / Dolby Vision / TrueHD Atmos` 等音画规格，对部分新款 OLED 电视不支持直通的纯 DTS 音轨自动降权（含双音轨豁免）。
- **传统多网页流程 vs LightingArrs**：告别在多个本地 WebUI 端口间反复切换、手动核对音画规格以及后台多个服务全天候常驻占内存的痛点；浏览器用完关闭标签页即归 `0 MB` UI 占用。

## 快速开始

1. 从 [Releases](https://github.com/RealRayTan/lighting-arrs/releases) 下载 `lighting-arrs.exe`，放入任意便携目录（如 `D:\LightingArrs`）双击运行；如尚未放置 `apps\prowlarr` 与 `apps\qbittorrent`，可直接在 **引擎休眠** 页一键自动部署并初始化配置；
2. 浏览器自动打开 `http://127.0.0.1:7860`，将鼠标移至屏幕最左边缘（或点击左上角悬浮药丸）展开侧边栏 → **设置**：
   - 填入你自己的 **TMDB API Key**（兼容 v3 Key 与 v4 Token）
   - 设置本地电影 / 剧集归档目录与闲置自动休眠时间
3. 在 **引擎休眠** 页可一键唤醒并打开本机 Prowlarr / qBittorrent / Jellyfin 原版管理界面。如本机使用 Mihomo / Clash 代理，可参考 [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml) 分流。

## 免责声明

本项目仅提供面向合法自建媒体库的开源本地服务编排、元数据展示与客户端控制界面，**不包含、不内置、不分发任何版权内容或第三方索引站地址**。用户应自行确保所接入的服务与管理的内容符合所在地法律法规。

## License

[MIT License](./LICENSE)
