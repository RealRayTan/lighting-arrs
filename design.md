# LightingArrs UI 架构与 Liquid Glass v2.0 实现规范

> **当前版本**：LightingArrs **v2.0.2**（已落地 8 条设计原则、BudouX 简中标题分词与自动化视觉验收闭环）  
> **设计宪法与指标**：见仓库根目录 [PRINCIPLES.md](./PRINCIPLES.md) 与 [GOALS.md](./GOALS.md)（单一真相源，本文档仅记录实现架构；UI 自测验收命令：`node scripts/verify-ui.mjs`）  
> **前端源码**：`web-ui/`（Vite 6 + React 19 + TypeScript + Tailwind CSS v4 + 官方 [`bilalgursen/liquid-glass`](https://github.com/bilalgursen/liquid-glass) v3.4）  
> **单文件嵌入**：`web-ui/scripts/pack-rust.mjs` 预压缩至 `crates/lighting-arrs/web-dist/{index.html.gz, app.css.gz, app.js.gz}`（总计 **~374 kB gzip**，含经批准的 BudouX 简中标题分词模型），由 `crates/lighting-arrs/src/server.rs` 通过 `include_bytes!` 单文件编译进 `lighting-arrs.exe`。

---

## 1. 核心光学哲学：真·Liquid Glass vs 传统高斯模糊

LightingArrs v2.0 摒弃了 v1.x 的大面积 CSS `backdrop-filter: blur()` 灰雾毛玻璃，全面采用 Apple SwiftUI `.glassEffect()` 与 `bilalgursen/liquid-glass` 的 **WebGL2 物理光学透镜模型**：

- **单共享 WebGL2 上下文 + 静止 0% GPU**：全页所有光学玻璃组件共用一个 WebGL2 渲染器，无交互/无位移时自动停帧；无 WebGL2 或开启 `prefers-reduced-motion` 时平滑回退到纯 CSS。
- **Glass on Controls, Plain Panels（控件玻璃、容器素面）**：仅交互控件与悬浮岛采用 WebGL2 光学折射（SDF 倒角法线 + 斯涅尔折射 + RGB 色散 + 菲涅尔高光），长列表、表单与日志终端保持干净素面，确保 120fps 与文字高可读性。
- **严格行高节律**：全站控件对齐 `32px (sm)` / `40px (md)` / `48px (lg)` 三档高度。

---

## 2. 已落地的 3 类统一药丸规范（Pill System）

为避免页面出现多种不协调胶囊，v2.0 将全站胶囊收敛为严格 3 类（定义于 `web-ui/src/index.css`）：

| 类型 | 实现方式 | 适用场景 | 视觉特征 |
| :--- | :--- | :--- | :--- |
| **① 只读信息胶囊** | `.lg-chip-meta`（纯 CSS 透明轻玻璃） | Hero 元数据（`4K UHD / 院线电影 / 年份 / 评分 / 原名`）、只读规格标签 | 静态不可点、无蓝底、无跑马灯滚动、一眼可扫读 |
| **② 分段单选器** | 官方 `GlassTabs`（`GlassLens` 游走透镜） | 侧栏主导航、Hero `01–06`、剧集分季、直搜分类、下载页 5 档上传限速、引擎日志 Tab | 暗色高亮必须用不透明实值（如 `dark:bg-[#2a2d36]`），父容器严禁 `overflow-hidden/auto` |
| **③ 可点独立轻玻璃胶囊** | `.lg-pill-btn`（统一轻玻璃胶囊） | 6 大厂牌精选按钮、详情页演职员胶囊、蓝光直搜与详情页筛选开关 | 统一内高光顶边、hover 微抬升提亮、轻量化不滥开 WebGL 画布 |

---

## 3. 全量界面模块与目录架构

```text
web-ui/src/
├── components/
│   ├── liquid-glass/        # 官方 bilalgursen/liquid-glass v3.4 源码（MIT）
│   ├── chrome/
│   │   ├── FloatingHeader.tsx   # 左右 40px GlassButtonGroup + 三态主题切换（跟随系统/暗色/亮色）
│   │   └── Sidebar.tsx          # 左边缘 18px 热区 + 素面浮栏 + 垂直 GlassTabs + 6 大厂牌
│   └── shared/
│       ├── MediaCard3D.tsx      # 3D 指针倾角 + 45° 镜面玻璃外框 + 菲涅尔内高光 + 悬停评分胶囊
│       └── ReleaseList.tsx      # 等高骨架屏 + 4K/国内火种列表 + BEP 15 探针 + 一键推送
├── lib/
│   ├── types.ts             # 全量 Rust API 契约类型
│   ├── api.ts               # apiJson / 同源 tmdbProxyImg / isProwlarrRunning
│   ├── format.ts            # 体积/速率/ETA/任务状态格式化与厂牌表
│   ├── releases.ts          # 4K 统一大档 + 国内 IPv6 火种排序 + 磁盘余量预警纯函数
│   └── commands.ts          # Spotlight 10 条引擎快捷指令
├── hooks/
│   ├── useTheme.ts          # system / dark / light 三态持久化与系统监听
│   └── useAppState.ts       # 状态 10s 同步、下载 2.2s 轮询 + Tablo 36 槽、SSE 日志流
├── views/
│   ├── DiscoverView.tsx     # 极简全出血 Hero（纯图标详情钮并入轮播栏）+ 5 条无裁边货架 + 厂牌页
│   ├── SearchView.tsx       # 分类 GlassTabs + 多维筛选 + 索引站下拉 + ReleaseList
│   ├── DownloadsView.tsx    # 健康诊断 + 36 柱 Tablo + 4 Tab 行内抽屉 + 吸底悬浮 5 档限速 Dock
│   └── EnginesView.tsx      # 状态自适应单滑块（滑动全部唤醒/休眠）+ 部署 + 物理网卡 + SSE 日志
└── modals/
    ├── SpotlightModal.tsx   # 全局 / 或 Ctrl+K，TMDB 检索 + > 10 条引擎命令 + 键盘导航
    ├── DetailModal.tsx      # 全宽无留白剧照 Hero + 演职员 + 动态分季 GlassTabs + 精简「搜索」
    ├── SettingsModal.tsx    # GlassSelect (embeddedRqbit 优先) + 磁盘余量表 + 官方 Switch 自启
    └── DeleteTaskModal.tsx  # 替换原生 confirm()：仅移除任务 vs GlassSlideToConfirm 彻底删文件
```

---

## 4. 前后端协作关键工程设计

1. **同源 TMDB 图片代理与双层缓存（彻底消除 CORS 污染与反复拉取）**
   - `crates/lighting-arrs/src/tmdb.rs` 新增 `fetch_image()`：严格白名单校验尺寸与文件名 + 有界内存 LRU/TTL 缓存（上限 160 张 / 32 MiB，2 小时 TTL）+ 12 并发信号量限流；
   - `crates/lighting-arrs/src/server.rs` 暴露 `/api/tmdb/img/{size}/{file}`，返回 `Cache-Control: public, max-age=604800, immutable` 与 `ETag`；
   - `web-ui/src/App.tsx` 为厂牌片单建立前端内存缓存 `brandCacheRef` 与请求序号守卫 `brandReqSeqRef`，反复进出 Apple TV+ / Netflix 0ms 秒出且零竞态。
2. **三态主题与跨明暗可读性**
   - 右上角支持 **跟随系统 / 暗色影院 / 亮色模式** 三态切换；
   - Discover Hero 区域独立锁定暗色子树与 `onLoad` 玻璃重采样触发，确保在亮色系统下顶栏胶囊、轮播 `01–06` 与下方「精选 4K 剧照推荐」标题零撞色。
3. **单文件极速构建与 CI 契约守卫**
   - `web-ui/dist/` 通过 `pack-rust.mjs` 以 gzip-9 打包进 `crates/lighting-arrs/web-dist/*.gz` 并随仓提交，GitHub Actions 无需额外 `npm ci` 即可秒级编译 Rust 单二进制；
   - `scripts/check-web.mjs` 持续守护 `.gz` 完整性、5 档 `data-cap-kb`、`embeddedRqbit` 首项默认与 `isProwlarrRunning()` 唤醒守卫。
