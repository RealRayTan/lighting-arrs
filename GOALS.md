# Project Goals

LightingArrs 的可量化验收目标，按优先级排列。每项目标均绑定真实测量的基线（Baseline）、明确目标（Target）、不可退步的护栏（Guardrail）与可复现检测命令（Method）。

## Project goals

### 1. 单文件轻量嵌入与零回归契约

- **Metric:** 预压缩前端产物总大小（`crates/lighting-arrs/web-dist/*.gz`，单位 kB）及 CI 契约/测试通过率
- **Baseline:** 374.1 kB gzipped（measured 2026-12-29，含经批准的 BudouX 简中标题分词模型，较接入前 344.4 kB 增加 29.7 kB），CI 静态契约与 Rust 测试全绿
- **Target:** ≤ 410 kB gzipped 且 `check-web.mjs` + `cargo fmt/clippy/test` 100% 通过（标准项）
- **Guardrail:** 任意 UI 改造不得引入重外部运行时依赖（如 SSR DOM 解析器 `linkedom`），总 gzip 包体不得超过 410 kB，且 5 档上传限速 / `embeddedRqbit` 首选 / `isProwlarrRunning` 契约零退化
- **Method:** `npm --prefix web-ui run build && node scripts/check-web.mjs && cargo test --workspace`

### 2. 全场景 UI 原则合规率（深/浅色 × 多视口 × 8 条原则）

- **Metric:** `scripts/verify-ui.mjs` 在 20 个核心界面状态（Dark/Light × 1440×900 & 1024×768 × 4 视图 + 3 弹窗）下的原则违规总数（条）
- **Baseline:** 0 条违规（measured 2026-12-29，较 033/028/007 探针扩容前基线 152 条与首轮 Liquid Glass 基线 56 条均已清零）
- **Target:** 持续维持 0 条违规（标准项，每次前端变更必跑）
- **Guardrail:** `consoleErrors === 0`、`pageErrors === 0`、视口内 `brokenImgs === 0`、`overflowPx === 0`，且 WebGL2 光学玻璃在所有视图正常渲染
- **Method:** `node scripts/verify-ui.mjs`

## Subsystem goals

### Web UI 可读性与光学玻璃清晰度 → serves project goal #2

- **Metric:** 顶栏左右 `data-glass-tone` 错裂次数、清晰玻璃图标细描边数（`strokeWidth < 2.15`）、主标题对比度（WCAG）
- **Baseline:** 顶栏错裂 0 次、细描边图标 0 处、主标题对比度 16.27–19.29:1（measured 2026-12-29）
- **Target:** 顶栏 `data-glass-tone` 错裂 0 次、细描边图标 0 处、主标题对比度 ≥ 4.5:1（标准项）
- **Guardrail:** 浅色/深色主题切换与跨 Hero 滚动时不得丢失玻璃折射层次或出现黑白割裂
- **Method:** `node scripts/verify-ui.mjs`（`header-tone-mismatch` / `thin-clear-glass-icon` / `low-h1-contrast` / `low-slide-contrast` 探针 + 实拍截图复核）

### Web UI 最弱分隔平面与结构化信息块 → serves project goal #2

- **Metric:** 假玻璃套壳弹窗数、Hero 只读玻璃胶囊数、下载页遥测分盒数、虚拟网卡套卡数、设置弹窗非输入套框数、Dock 常规磁盘套框数
- **Baseline:** 全部为 0（measured 2026-12-29，较扩容基线设置页套框 2 + Dock 套框 6 清零）
- **Target:** 维持全部为 0，Hero 只读玻璃胶囊 ≤ 1（标准项）
- **Guardrail:** `Spotlight` / `Settings` 真通透玻璃下的表单文字对比度 ≥ 4.5:1；`DetailModal` 素面弹窗保持完整键盘 Esc / 点击遮罩关闭 / 焦点管理
- **Method:** `node scripts/verify-ui.mjs`（`faux-glass-modal-shell` / `hero-meta-pill-spam` / `downloads-bento-telemetry` / `virtual-nic-boxed-cards` / `modal-nested-non-input-border` / `dock-nested-border` 探针）

### Web UI 几何同心度与视觉对齐精度 → serves project goal #2

- **Metric:** 嵌套圆角最大误差 `|(r_out - pad) - r_in|`（px）、设置页双列对齐误差（px）、Peers 表左对齐数字列数、孤立控件分裂数
- **Baseline:** 嵌套圆角误差 0px、设置页双列 `height=0px / topY=0px / radius=0px`、Peers 表数字左对齐 0、Hero 孤立圆钮 0、搜索页原生 HTML select 伪装胶囊 0（measured 2026-12-29，较基线 8 处数字列左对齐清零）
- **Target:** 嵌套圆角误差 ≤ 3px、设置页双列 `height ≤ 1.5px / topY ≤ 2.5px / radius ≤ 4px`、Peers 表数字列全部右对齐、Hero 合并控制条且无原生 HTML select 伪装胶囊（标准项）
- **Guardrail:** 所有交互组件维持 `32 / 40 / 48px` 行高节律与完整键盘无障碍操作
- **Method:** `node scripts/verify-ui.mjs`（`log-non-concentric` / `detail-close-non-concentric` / `dock-non-concentric` / `settings-row-misaligned` / `split-hero-controls` / `raw-select-styled-as-pill` / `table-number-left-aligned` 探针）

### Web UI 跨状态布局稳定性（Layout Shift） → serves project goal #2

- **Metric:** 20 屏累积布局偏移 `CLS`、弹窗开启前后主容器/顶栏横向位移（px）、搜索筛选胶囊切换相邻位移（px）、未占位 Logo 槽数、动态进度缺等宽预留数
- **Baseline:** `CLS` 0.0000–0.0426（均 < 0.05）、弹窗横向位移 0.0px、筛选胶囊切换位移 0.0px、`scrollbar-gutter: stable` 全屏生效、未占位 Logo 槽 0、动态进度预留缺失 0（measured 2026-12-29，较基线 `CLS` 0.2633 与弹窗横向偏移 15px 显著收敛）
- **Target:** 全场景 `CLS ≤ 0.05`、弹窗横向位移 ≤ 0.5px、筛选切换位移 ≤ 0.5px、`scrollbar-gutter: stable` 与媒体/骨架屏占位 100% 合规（标准项）
- **Guardrail:** 弹窗退出过渡动画（150ms）与滚动锁保持正常，不得为规避 CLS 禁用合法进出场过渡或破坏移动端溢出裁切
- **Method:** `node scripts/verify-ui.mjs`（`scrollbar-gutter-missing` / `modal-open-horizontal-shift` / `filter-pill-toggle-shift` / `cls-over-budget` / `logo-unreserved-slot` / `dynamic-number-unreserved-width` 探针）

### Web UI 现代中英文排版与避头尾守恒 → serves project goal #2

- **Metric:** 标题缺 `text-wrap: balance` / BudouX 分词数、正文缺 `text-wrap: pretty` 数、`:lang(zh)` 缺 `text-autospace`/`text-spacing-trim` 或代码框误继承数、破坏避头尾的 `break-all` 数、截断无悬停 `title` 数
- **Baseline:** 全部为 0，`DetailModal` 中文长简介启用 `text-align: justify`（`max-width: 36em`），正文恢复比例数字且动态数值列显式 `tabular-nums`（measured 2026-12-29，较扩容基线 104 处排版违规清零）
- **Target:** 全部中英文排版探针维持 0 违规（标准项）
- **Guardrail:** BudouX 必须直连 `parser.js` + `zh-hans.js` 避免打入 `linkedom` 或其他语言模型，保持单文件包体守在 410 kB 护栏内
- **Method:** `node scripts/verify-ui.mjs`（`heading-no-balance` / `paragraph-no-pretty` / `zh-missing-autospace` / `mono-autospace-not-disabled` / `zh-missing-spacing-trim` / `body-forces-tabular-nums` / `pill-missing-nowrap` / `break-all-kills-kinsoku` / `budoux-heading-missing` / `detail-zh-prose-not-justified` / `truncated-text-missing-title` 探针）

## Met goals

- 2026-12-29 — v2.0.2（阶段 1）Liquid Glass UI 自测自验收闭环目标达成：`scripts/verify-ui.mjs` 违规数 `56 -> 0`（20 屏深/浅色全绿），护栏 `web-dist/*.gz` 332.8 kB → 344.4 kB（< 360 kB 上限）、`consoleErrors = 0`、`pageErrors = 0`、`brokenImgs = 0`、`overflowPx = 0`，两轮视觉截图复核全部通过。
- 2026-12-29 — v2.0.2（阶段 2）复杂布局 / 零布局偏移 / 中英文排版（Vibe Design Tips 033/028/007）闭环目标达成：`scripts/verify-ui.mjs` 扩容后违规数 `152 -> 0`（20 屏深/浅色全绿），最大 `CLS` `0.2633 -> 0.0426`（Discover/Modals/Search/Downloads-Idle 均 `0.000–0.001`），弹窗横向位移 `15.0px -> 0.0px`，护栏 `web-dist/*.gz` 344.4 kB → 374.1 kB（含 BudouX 简中分词，≤ 410 kB 上限）、`consoleErrors = 0`、`pageErrors = 0`、`brokenImgs = 0`、`overflowPx = 0`，目视截图复核全部通过。
