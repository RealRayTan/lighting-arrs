# Design Principles

LightingArrs 的持久决策原则，按**优先级从高到低**排列。当两条原则发生冲突时，**序号靠前者优先**。Agent 在提出方案或做任何取舍前必须先加载本文件；本文件的任何修改均需由维护者明确批准。

## 1. 单文件轻量与低内存优先（Single-File Lightweight Runtime Over Heavy Stacks）

**Rule:** When richer UI/runtime capabilities conflict with single-exe embedding (`crates/lighting-arrs/web-dist/*.gz`), ~20 MB idle RAM, and Node-free Rust release CI, choose the lightweight single-file architecture.
**Because:** LightingArrs 的核心价值是让 Windows 用户把单个 `lighting-arrs.exe` 放在任意目录双击即用、常驻托盘几乎无感；引入重运行时或臃肿依赖会直接摧毁用 Rust 重写的意义。
**Example:** 否决引入 Electron/WebView2、几百 KB 的图表/图标全量包，或在 GitHub Actions Rust Release 流程中强制 `npm ci`；前端产物继续通过 `pack-rust.mjs` 以 gzip-9 随仓嵌入，仅对经维护者批准的高收益轻量能力（如中文标题分词 BudouX）按 `GOALS.md` 上限（≤ 410 kB）放行。

## 2. 引擎状态诚实与操作显式安全（Honest Engine State & Explicit Safety Over Optimistic Shortcuts）

**Rule:** When shorter or smoother UX flows conflict with truthful engine wake/sleep status, explicit anti-TUN/disk/upload-cap guardrails, or physical friction on destructive actions, choose honesty and explicit safety.
**Because:** 后台悄悄拉起外部进程、隐藏防 PCDN 上行限速、或允许一键误删几十 GB 本地影片目录，都会不可逆地破坏用户对本地管理工具的信任。
**Example:** 保留 `isProwlarrRunning()` 诚实区分「冷启索引器」与「直接搜索」；保留下载页 5 档上传上限与 `embeddedRqbit` 首选契约；删除本地媒体文件强制走 `GlassSlideToConfirm` 滑动确认，否决改回普通弹窗一键删除。

## 3. 跨明暗与复杂背景的可读性压过纯粹通透（Legibility Beats Glass Purity）

**Rule:** When pure `clear` glass transparency conflicts with text/icon legibility across light/dark themes or high-contrast movie artwork, choose legibility via calibrated tint, feathered scrims, or heavier stroke weight.
**Because:** LightingArrs 的悬浮控件会压在不可预测的 TMDB 剧照上，并在深/浅色页面间切换；看不清文字或左右玻璃一白一黑的「真透明」会让界面立刻失能。
**Example:** 顶栏 `FloatingHeader` 左右 `GlassButtonGroup` 必须在同一明暗模式下保持一致的 `data-glass-tone` 与足够对比度；Discover Hero 顶部增加柔和暗色羽化护罩；透明玻璃上的图标描边从 `2` 提高到 `2.25`；浅色模式 `GlassSlideToConfirm` 轨道文字保证清晰可辨，否决为了更透而牺牲可读性。

## 4. 内容层最弱分隔与结构化信息块，玻璃只属交互体（Weakest-Separator Flat Plane & Structured Blocks; Glass Only on Interactive Controls）

**Rule:** When organizing dense content, metrics, or lists conflicts with adding borders, boxes-in-boxes, `Label: value` prose stacks, or opaque slabs inside glass shells, choose the weakest separator that works (`space -> hairline -> pale fill -> border`), fixed corner positions, grouped 2–3 column short-fact blocks, and data-matched components — reserving borders for standalone interactive objects and Liquid Glass strictly for interactive controls and floating tool surfaces.
**Because:** 分隔本身不传递信息，越重越抢注意力；框中框、逐行「标签：值」与把只读属性套进玻璃壳或边框，会让复杂界面瞬间显得拥挤并模糊「可操作 vs 只读」的边界。
**Example:** 下载页「下行 / 上行 / 速率趋势」压在同一平面按三列网格排布，底部 Dock 磁盘块与 `SettingsModal` 磁盘/自启行改用浅底色去外框（边框仅留给输入框与下拉选择器）；引擎卡短元数据收敛为标签在上、值在下的紧凑信息块并固定左上标题/右上状态/底部操作位；`SpotlightModal` 与 `SettingsModal` 去实心内板做真通透玻璃，承载长图文的 `DetailModal` 保持干净素面弹窗。

## 5. 关联操作共一玻璃，几何与视觉对齐自洽（Unified Glass Surfaces, Concentric Geometry & Optical Alignment）

**Rule:** When per-control styling conflicts with merging related actions into one shared glass body, concentric nested corners (`r_in = r_out - padding`), baseline alignment for mixed-size text, left-text / right-number table columns, or optical centering, choose unified glass surfaces and rigorous geometric/optical alignment.
**Because:** 拆散的按钮、同排高低圆角不齐的控件、左对齐的数字表列与几何居中却视觉偏左的播放三角，会直接暴露拼凑感并削弱信息扫读效率。
**Example:** Discover Hero 右下角将详情与暂停合并入同一枚 `GlassButtonGroup`，播放三角向右视觉微调约 1/6 宽；`DetailModal` 关闭钮与悬浮 Dock 满足同心圆角；`SettingsModal` 同排双列控件统一高度、基线与圆角；`SearchView` 索引站选择器使用 `GlassDropdownMenu` 而非原生 HTML select；下载页 Peers 表「已拉取 / 已上传」表头与数据列统一右对齐且同行异字号按 `align-items: baseline` 对齐。

## 6. 跨状态布局零偏移（Zero Layout Shift Across States）

**Rule:** When compact initial sizing, weight-based active highlights, or deferred media/error insertion conflicts with keeping every element stationary across loading, busy, active, error, numeric-update, and dialog states, choose pre-reserved space, constant-width active/busy states, and `scrollbar-gutter: stable`.
**Because:** 正在阅读的正文被晚到的 Logo/骨架屏推走、点击筛选胶囊后右侧按钮逃离光标下方、或滚动条显隐导致整页横向跳动，都会直接打断视线并诱发误触。
**Example:** `html` 启用 `scrollbar-gutter: stable` 防止切页与弹窗开关横向偏移；`.lg-pill-btn` 选中态不改变 `font-weight`（靠高对比底色区分），避免切换筛选时挤动相邻胶囊；Hero/详情 Logo 预留固定高度槽、`ReleaseList` 骨架屏与真实列表共用外框和列宽；动态进度百分比与速率预留等宽 `ch` 空间并右对齐；异步保存/探针按钮在忙态锁定宽度不挤动相邻控件，否决仅靠最终态排版忽略中间态尺寸。

## 7. 现代中英文排版精度与避头尾守恒（Modern CJK-Latin Typographic Precision & Kinsoku Preservation）

**Rule:** When default browser text wrapping or crude `break-all` / `line-break: anywhere` overflow hacks conflict with balanced headlines, BudouX Chinese word-break semantics, CJK-Latin auto-spacing, punctuation trimming, single-line buttons, or preserving Chinese line-start/line-end rules (避头尾), choose progressive-enhancement CSS typography switches and BudouX heading breakpoints.
**Because:** 中英文混排粘连、行首开引号缩进半字、标题拆词（「用户体 / 验」）、Flex 省略号失效以及 `break-all` 破坏标点避头尾，会在细节上持续消耗阅读耐心。
**Example:** 全局对 `h1–h3, th` 启用 `text-wrap: balance`、对正文段落启用 `text-wrap: pretty`；在 `:lang(zh)` 下启用 `text-autospace: normal` 与 `text-spacing-trim: trim-start`（代码/日志/输入框关闭 autospace）；长中文标题与影视标题接入 BudouX 简中分词插入 `wbr` 断点配合 `word-break: keep-all` + `overflow-wrap: anywhere`；仅对 `DetailModal` 中宽行中文简介/传记（约 32–36em）启用 `text-align: justify`，其余短文本与混排列表左对齐；动作按钮统一 `white-space: nowrap`，Flex 截断必带 `min-width: 0` 与悬停 `title` 提示，全站禁用破坏避头尾的 `break-all` / `line-break: anywhere`（改用 `overflow-wrap: anywhere`），并将 `tabular-nums` 精准收束到动态数值与表格列。

## 8. 全站物理动效同源，静止零 GPU 开销（Coherent Physical Motion, Zero Idle Cost）

**Rule:** When adding eye-catching per-component animations conflicts with a shared spring/press-feedback vocabulary, `prefers-reduced-motion`, or 0% idle GPU usage, choose coherent physical motion with zero idle cost.
**Because:** 同一屏幕里左边按钮按下缩小、右边按钮按下膨胀，或静止页面持续空转渲染，既割裂手感又违背轻量本地工具的克制气质。
**Example:** 统一交互胶囊与按钮的按压阻尼反馈节奏，避免同屏物理观打架；WebGL2 与弹簧循环在静止后自动停帧；所有位移/缩放动效在 `prefers-reduced-motion: reduce` 下平滑退化，否决常驻装饰性循环闪烁动画。

## Changelog

- 2026-12-29 — Initial 6 principles distilled from project history, `design.md`, and Douasa's Liquid Glass design article; approved with maintainer sign-off (engineering guardrails prioritized over visual craft; Spotlight/Settings translucent glass, DetailModal plain surface).
- 2026-12-29 — Amended #4/#5 and added #6 (Zero Layout Shift) & #7 (Modern CJK-Latin Typography, shifting Motion to #8) from Vibe Design Tips #033, #028, #007 and codebase audit; approved with maintainer sign-off (layout stability & typography ranked above motion; BudouX Simplified Chinese heading word-break approved with bundle guardrail raised to 410 kB; `text-align: justify` scoped strictly to DetailModal long Chinese synopses/biographies).
