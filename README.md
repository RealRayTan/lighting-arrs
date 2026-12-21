<p align="center">
  <img src="./crates/lighting-arrs/assets/icons/icon-256.png" width="96" height="96" alt="LightingArrs Logo" />
</p>

<h1 align="center">LightingArrs</h1>

<p align="center"><strong>给 Windows 影音党准备的「私人 Apple TV 影院 + 一键 4K 蓝光原盘下载器」</strong></p>

[![Release: v1.0.2](https://img.shields.io/badge/Release-v1.0.2-ffffff?style=flat-square)](https://github.com/RealRayTan/lighting-arrs/releases)
[![Binary: ~4.3 MB](https://img.shields.io/badge/Single%20EXE-~4.3%20MB-30d158?style=flat-square)](#实测性能与体积)
[![Platform: Windows 10/11](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square)](#怎么上手使用)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](./LICENSE)

---

## 一、用大白话说：这到底是个什么东西？

如果你平时喜欢在电脑或电视（比如接 LG OLED 电视 + Jellyfin / Plex / Kodi）上看 **4K 蓝光原盘电影** 或 **整季美剧/英剧**，`LightingArrs` 就是帮你把 **「找片 → 挑高清版本 → 下载入库」** 整套流程合二为一的小工具。

打开它，你会看到一个像 **Apple TV** 一样干净高级的暗夜影院界面：
- 满屏电影剧照 + **官方透明片名 Logo** + 16:9 宽屏卡片 + 鼠标移到屏幕左边缘自动滑出的**液态玻璃侧边栏**；
- 支持按 **Apple TV+ / HBO / A24 / Disney / Netflix** 厂牌逛片，或者点导演/演员看他的全部代表作；
- 看到想看的电影或整季剧，直接点进去，点一下 **「搜 4K 蓝光」**，再点一下 **「下载」**，文件就会全速下好并自动放进你的电影库或剧集库，等你打开 Jellyfin / Plex / Kodi 直接无损播放。

而且它**非常轻**：整个软件编译出来只有一个 **4.3 MB 的 `.exe`**，不用装 Docker，不用开虚拟机，平时不下载的时候后台只占 **几 MB 到十几 MB 内存**，打游戏、看片完全感觉不到它的存在。

---

## 二、它有什么用？

1. **像逛流媒体一样找片，而不是对着一堆英文文件名发呆**
   - 平时不启动任何下载或索引服务，直接用 TMDB 数据铺出高颜值海报墙、简介、评分、演职员表和预告片，想看什么点什么。
2. **帮你自动挑「最适合自己电视」的蓝光版本**
   - 同一部电影搜出来几十个种子，哪个是真 4K Remux、哪个带杜比视界（Dolby Vision）、哪个是 TrueHD 全景声、哪个是新款电视（比如 LG OLED C5）不支持直通的纯 DTS 音轨，肉眼一行行看非常费劲。
   - `LightingArrs` 会自动给每个结果打标签、算评分排序：**优先把 `4K + REMUX + Dolby Vision + TrueHD Atmos` 顶到最前面**，把纯 DTS 源自动往后排（同时保留双音轨保护，不误杀好原盘）。
3. **只留最核心的两个引擎，且用完自动「睡死」省内存**
   - 传统的 `*Arr` 全家桶动辄要装 Docker + 5、6 个常驻后台服务（Radarr / Sonarr / Bazarr / Prowlarr / 下载器），平时不干活也要吃掉 1–3 GB 内存，对「整季打包下、不追周更」的人来说太重了。
   - `LightingArrs` 彻底砍掉了所有多余组件，只管 **Prowlarr（聚合搜索源）+ qBittorrent（隐藏专业 BT 下载器）** 两个核心；**平时两个都关着（0 MB 占用），点搜索才自动唤醒 Prowlarr，点下载才自动唤醒 qBittorrent，下完闲置自动优雅关停休眠。**
4. **国内宽带 + 代理环境友好**
   - 底层 qBittorrent 走物理网卡直连 + TCP-only（不走代理流量、抗宽带 UDP 限速）+ 防 PCDN 上传限速与完结停种 + `Posix` 磁盘模式（防 80 GB 蓝光原盘撑爆 Windows 内存）。

---

## 三、跟我平时「自己上网搜资源 → 复制磁力 → 扔进下载器」有什么区别？

很多人会问：*「我直接打开浏览器去资源站搜一下，复制磁力链接粘进下载器不就行了吗？干嘛还要用这个？」*

最直观的对比看下面这张表：

| 对比环节 | 平时手动「搜网站 → 下磁力」 | 用 `LightingArrs` |
| :--- | :--- | :--- |
| **1. 找片过程** | 要自己记十几个网站网址，挨个打开、关广告、弹窗、忍受失效链接 | **一个统一搜索框 / Apple TV 海报墙**，一次聚合搜索你配好的所有源，零广告弹窗 |
| **2. 挑蓝光版本** | 面对一堆 `2160p.REMUX.DV.TrueHD.DTS-HD...` 密密麻麻的英文标题，肉眼筛选极易下错音轨（电视没声音） | **自动拆出 `4K / REMUX / Dolby Vision / TrueHD` 彩色规格标签并自动打分排序**，一眼点中最好的版本 |
| **3. 下整季电视剧** | 要手动拼英文剧名 + `S01` / `Complete`，下完还要手动选文件夹挪来挪去 | 详情页自带 **第 1 季 / 第 2 季 / 全季合集** 一键快捷搜索，点「下到剧集」直接落进剧集库，电影直接落进电影库 |
| **4. 下载与后台管理** | 下载器常驻占内存、容易误走代理耗流量、下完忘记关一直满速上传触发宽带限速、或者开着一堆丑网页来回切 | **下载器隐藏托管、直连物理宽带、防 PCDN 限速**；平时托盘仅占 **~2–12 MB**，搜片/下载按需冷启，下完自动休眠归零 |
| **5. 界面与体验** | 网页东一个西一个，工具感极重 | **Apple TV 级液态玻璃暗夜界面**，浏览器原生 120Hz 丝滑，用完关掉标签页 UI 占用直接变 `0 MB` |

**一句话总结区别：**
手动找资源像「自己去菜市场各个摊位挨个比价挑菜再自己拎回家」；`LightingArrs` 像「坐在沙发上翻一本精致的电子菜单，看中哪道菜点一下，后厨自动去所有渠道挑最新鲜的那份、按你家灶具规格配好料，直接端上桌，吃完厨房自动关灯省电」。

---

## 四、实测性能与体积

| 项目 | 实测数据 |
| :--- | :--- |
| **主程序单文件体积** | **`4.35 MB`**（`lighting-arrs.exe`，纯 Rust 编译，零 Node / Electron / WebView2） |
| **待机常驻内存（0 引擎运行）** | **独占内存 `~2.2 MB`**（加载并缓存全部 TMDB 海报与 Logo 后约 `~12 MB`，**0 MB 显存**） |
| **引擎休眠机制** | Win32 Job Object + IOCP 零轮询内核守护；退出或休眠前先走 HTTP API 优雅落盘，杜绝数据库损坏与僵尸进程 |
| **支持引擎** | 仅 `Prowlarr`（聚合索引器）+ `qBittorrent`（便携隐藏 BT 下载器） |

---

## 五、怎么上手使用？

### 1. 准备便携引擎目录
将官方便携版 **Prowlarr** 与 **qBittorrent**（开启 `profile` 便携模式，可参考 [templates/qbittorrent.ini.template](./templates/qbittorrent.ini.template)）放入同一个目录，例如 `D:\LightingArrs`：

```text
D:\LightingArrs\
├── lighting-arrs.exe          # 本项目编译出的单文件主程序
├── lighting-arrs.json         # 首次在网页设置保存后自动生成
├── apps\
│   ├── prowlarr\              # Prowlarr Windows x64 便携包
│   └── qbittorrent\           # qBittorrent Windows x64 便携包 (含 profile/)
└── config\
    └── prowlarr\              # Prowlarr 数据目录
```

### 2. 从源码编译 `lighting-arrs.exe`

需要 Rust 工具链（`1.80+`）：

```powershell
cargo build --release --bin lighting-arrs
```

编译完成后，把 `target\release\lighting-arrs.exe` 复制到上面的目录双击运行，浏览器会自动打开 `http://127.0.0.1:7860`。

### 3. 1 分钟初始化配置
1. 鼠标移至屏幕最左边缘（或点击左上角悬浮玻璃药丸）展开侧边栏，点左下角 **「设置」**：
   - 填入免费的 **TMDB API Key**（自动兼容 v3 API Key 与 v4 Bearer Token；也可通过系统环境变量 `TMDB_API_KEY` 传入）
   - 填好你的 **电影目录**（如 `D:\电影`）与 **剧集目录**（如 `D:\电视剧`），保存时会自动同步写入 qBittorrent 分类路径
   - 按需调整 **闲置自动休眠分钟数**（默认 15 分钟）与 **开机静默自启**
2. 切到 **「引擎休眠」**，点 Prowlarr 卡片的 **「唤醒并打开 WebUI ↗」**，在里面按需添加你自己使用的合法索引源即可开始搜片下载。
3. 如果本机使用 Mihomo / Clash 等代理工具，建议参考 [docs/proxy-routing-example.yaml](./docs/proxy-routing-example.yaml) 让 `qbittorrent.exe` 保持 `DIRECT` 直连，仅让 `lighting-arrs.exe`（TMDB 元数据）与 `Prowlarr` 走稳定代理节点。

---

## 仓库结构

```text
Cargo.toml                     # Rust Workspace (lighting-arrs-core + lighting-arrs)
crates/
├── lighting-arrs-core/        # Win32 Job Object + IOCP 守护、Prowlarr/qB 桥接、LG C5 评分
└── lighting-arrs/             # 4.35 MB 托盘守护 + axum 本地服务 + TMDB 代理 + 内嵌暗夜 WebUI
    ├── build.rs               # 程序化生成闪电图标并嵌入 Win32 资源与 PerMonitorV2 清单
    ├── src/                   # main.rs / server.rs / tmdb.rs / tray_win32.rs
    └── web/                   # index.html / app.css / app.js (纯原生，零前端构建工具)
docs/
└── proxy-routing-example.yaml # Mihomo / Clash 分流模板
templates/
└── qbittorrent.ini.template   # qBittorrent 便携模式 + Posix DiskIO + TCP-only 参考模板
```

## 免责声明

本项目仅提供面向合法自建媒体库的开源本地编排工具、元数据浏览界面与下载器控制面板，**不包含、不分发任何影视版权内容或资源站点地址**。请自行确保所接入的索引源与下载内容符合所在地法律法规。

## License

[MIT License](./LICENSE)
