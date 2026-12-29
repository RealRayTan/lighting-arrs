# Research: Liquid Glass UI Audit vs Douasa Design Spec

- **Date:** 2026-12-29
- **Verdict:** adopt
- **Ask from:** Maintainer review of `https://x.com/double_asa/status/2137569493551296690` against LightingArrs v2.0.1 Web UI

## Claim

Applying Douasa's Liquid Glass composition principles (flattened content planes, Swiss grid spacing, glass strictly on interactive controls, calibrated tinted clarity, concentric corners, and coherent press feedback) to LightingArrs v2.0.1 will reduce Chrome CDP UI principle violations from 56 to 0 across 20 Dark/Light screens without exceeding the 360 kB gzipped embedded bundle guardrail or regressing any Rust/UI contract.

## Principles check

- [x] 1. 单文件轻量与低内存优先
- [x] 2. 引擎状态诚实与操作显式安全
- [x] 3. 跨明暗与复杂背景的可读性压过纯粹通透
- [x] 4. 内容层扁平化，玻璃只属于独立交互体
- [x] 5. 关联操作共一玻璃，几何与圆角必须自洽
- [x] 6. 全站物理动效同源，静止零 GPU 开销

## Goals check

- Target metric + baseline: `scripts/verify-ui.mjs` violations `56 -> 0` across 20 screens (measured 2026-12-29).
- Guardrails at risk: `crates/lighting-arrs/web-dist/*.gz <= 360 kB` (baseline 332.8 kB), `consoleErrors = 0`, `pageErrors = 0`, `check-web.mjs` & `cargo test --workspace` green.

## Cheapest falsifying check

Run deterministic local fixture server (`scripts/ui-fixture-server.mjs`) + headless Chrome CDP geometric/contrast/DOM probe (`scripts/verify-ui.mjs`) before and after edits, followed by manual visual inspection of all dark/light PNG captures. Adopt changes only when automated probes hit 0 violations AND visual inspection confirms clear legibility and glass depth.

## Evidence

- **Baseline (2026-12-29, v2.0.1):** `node scripts/verify-ui.mjs` reported **56 violations** across 20 Dark/Light screens (`thin-clear-glass-icon: 20`, `faux-glass-modal-shell: 6`, `downloads-bento-telemetry: 6`, `dock-non-concentric: 6`, `hero-meta-pill-spam: 4`, `split-hero-controls: 4`, `detail-close-non-concentric: 2`, `settings-row-misaligned: 2`, `raw-select-styled-as-pill: 2`, `virtual-nic-boxed-cards: 2`, `log-non-concentric: 2`). Bundle gzipped: `332.8 kB`. Visual inspection additionally caught `GlassSelect` refracting the dark hero behind `SettingsModal` and low-contrast light-mode slide shimmer.
- **Pass 1 (2026-12-29):** `56 -> 0` automated violations across all 20 screens (`344.4 kB` gzipped, `0` console/page/image/overflow errors). Visual eye-check caught 4 secondary polish items: uneven vertical divider heights in `DownloadsView` telemetry (`items-end` vs `items-stretch`), double horizontal rule between `EnginesView` NIC list and Logs, subtle 1px border on `DetailModal` top hero bleed, and clear-inside-glass tinting on `Spotlight`/`Settings` internal buttons.
- **Pass 2 (2026-12-29):** All 4 visual polish items resolved; `node scripts/verify-ui.mjs` confirmed **0 violations** across 20 screens (`344.4 kB` gzipped <= `360 kB` guardrail), and visual inspection confirmed clean glass depth, Swiss alignment, and legibility across both Dark and Light modes.

## Verdict and next step

Adopted and verified via two-pass automated CDP + visual review loop. Keep `PRINCIPLES.md`, `GOALS.md`, and `node scripts/verify-ui.mjs` as the standing gate for all future frontend edits.
