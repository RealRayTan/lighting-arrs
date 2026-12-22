<p align="center">
  <img src="./crates/lighting-arrs/assets/icons/icon-256.png" width="88" height="88" alt="LightingArrs Logo" />
</p>

<h1 align="center">LightingArrs</h1>

<p align="center">
  <strong>Windows 轻量本地媒体控制台</strong>
</p>

<p align="center">
  <a href="https://github.com/RealRayTan/lighting-arrs/releases"><img src="https://img.shields.io/badge/Release-v1.1.0-ffffff?style=flat-square" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Single%20EXE-~4.6%20MB-30d158?style=flat-square" alt="Single EXE" />
  <img src="https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square" alt="Windows" />
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="MIT License" /></a>
</p>

---

## 这是什么？

`LightingArrs` 是一个纯 Rust 写的 Windows 单文件本地控制台（约 **4.6 MB**，不用装 Docker，也不套 Electron / WebView2）。

它用一个仿 Apple TV 风格的暗色网页界面，把 **TMDB 影视信息浏览**、本机 **Prowlarr** 索引管理与 **qBittorrent** 任务队列整合到同一个入口，并能直接联动本机的 **Jellyfin / Plex / Kodi** 媒体库。不用在多个本地端口间来回切换，也不用让这些后台工具全天挂着占内存。

## 核心特点

- **用时启动，闲置自动休眠**：平时后台只占约 **2–12 MB** 内存（不占显存）。只在需要操作时才自动唤醒本机 `Prowlarr` 和 `qBittorrent`，闲置一段时间后自动停止释放内存；关掉浏览器标签页，界面本身占用的内存也会归零。
- **一键初始化与网卡绑定**：如果目录里还没有本机组件，可在界面里一键拉取官方便携版 `Prowlarr` / `qBittorrent` 并写入基础配置（含磁盘 I/O 与限速项）。程序还能自动区分物理网卡与代理虚拟网卡（TUN），支持一键将本地客户端绑定到物理网卡，避免直连流量误走代理。
- **家庭影院音画规格筛选**：自动识别并标注 `4K / REMUX / Dolby Vision / TrueHD Atmos` 等常见音视频规格；针对部分新款 OLED 电视无法直通的纯 DTS 音轨自动降低排序优先级（含多音轨文件豁免）。
- **开箱即用的暗色网页界面**：单文件内置全部前端文件，无外部网络依赖；支持平滑的页面过渡动画、`/` 快捷检索和实时运行日志查看，打开浏览器就能用。

## 快速开始

1. 前往 [Releases](https://github.com/RealRayTan/lighting-arrs/releases) 下载 `lighting-arrs.exe`，放到任意文件夹（如 `D:\LightingArrs`）双击运行。
2. 浏览器会自动打开 `http://127.0.0.1:7860`。将鼠标移到屏幕最左边缘（或点击左上角按钮）展开侧边栏：
   - 进入 **设置**，填入你自己的 **TMDB API Key**（v3 Key 和 v4 Token 都支持），设好本地媒体归档目录和闲置休眠时间；
   - 如果尚未放置 `apps\prowlarr` 和 `apps\qbittorrent`，可在 **引擎休眠** 页一键初始化本地组件。
3. 在 **引擎休眠** 页也可以随时唤醒并打开本机 Prowlarr / qBittorrent / Jellyfin 的原版管理界面。如果电脑开启了 Mihomo / Clash 代理，可参考 [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml) 配置分流规则。

## 免责声明

本项目仅是一个面向个人自建媒体库的开源本地管理工具与前端控制界面，**不包含、不内置、也不分发任何版权内容或第三方索引站地址**。请自行确保所接入的本地服务与管理的媒体内容符合当地法律法规。

## License

[MIT License](./LICENSE)
