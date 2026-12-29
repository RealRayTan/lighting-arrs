# Empirical Audit: Crowded Layouts, Layout Shift & CJK-Latin Typography (033 / 028 / 007)

- **Date:** 2026-12-29
- **Verdict:** adopt
- **Goals served:** Project Goal #1 (Single-file lightweight bundle <= 410 kB with BudouX) & Project Goal #2 (Zero UI principle violations across 20 screens)
- **Principles applied:** P1, P4, P5, P6, P7

## Hypothesis

Distilling Vibe Design Tips #033 (Crowded Layouts), #028 (Layout Shift), and #007 (CJK-Latin Typography CSS Switches) into `PRINCIPLES.md`, backing them with real Chrome Headless CDP DOM/CLS/interaction probes in `scripts/verify-ui.mjs`, and fixing every measured violation will eliminate real layout jitter, box-in-box clutter, and CJK typographic defects while keeping the embedded single-exe gzipped frontend bundle under the approved 410 kB ceiling.

## Method

1. Added live CDP probes to `scripts/verify-ui.mjs` covering separator escalation (`modal-nested-non-input-border`, `dock-nested-border`), numeric table alignment (`table-number-left-aligned`), layout stability (`scrollbar-gutter-missing`, `modal-open-horizontal-shift`, `filter-pill-toggle-shift`, `cls-over-budget` via `PerformanceObserver`, `logo-unreserved-slot`, `dynamic-number-unreserved-width`), and modern CJK-Latin typography (`heading-no-balance`, `paragraph-no-pretty`, `zh-missing-autospace`, `mono-autospace-not-disabled`, `zh-missing-spacing-trim`, `body-forces-tabular-nums`, `pill-missing-nowrap`, `break-all-kills-kinsoku`, `budoux-heading-missing`, `detail-zh-prose-not-justified`, `truncated-text-missing-title`).
2. Measured the honest pre-fix baseline against the existing `crates/lighting-arrs/web-dist/*.gz`.
3. Iterated through 5 build-probe-inspect passes, fixing every real defect uncovered by telemetry and visual screenshot inspection.

## Results

| Iteration | Bundle (`web-dist/*.gz`) | Violations (20 screens) | Max CLS | Modal Open Shift | Key Findings / Fixes |
| --- | --- | --- | --- | --- | --- |
| Baseline (`v2-baseline`) | 344.4 kB | 152 | 0.2633 | 15.0 px | Exposed real CLS spike (`0.21+`), missing `scrollbar-gutter: stable`, Peers table left-aligned numbers, modal/dock nested borders, `break-all` breaking kinsoku, missing CSS typography switches & BudouX |
| Pass 1 (`v2-pass1`) | 495.0 kB (over budget!) | 23 | 0.2582 | 15.0 px | Caught 3 deep defects: `budoux` default entry pulled Node `linkedom` (+125 kB); `:lang(zh)` beat `input` specificity on `text-autospace`; `DetailModal` unmounted body content during 150ms exit fade (`h: 900 -> 270`, `dy: +347px`, CLS `0.2177`) |
| Pass 2 (`v2-pass2`) | 374.1 kB (pass) | 14 | 0.2611 | 15.0 px | Direct Vite alias to `budoux/module/parser.js` + `zh-hans.js` dropped 120.9 kB; `html:lang(zh)` cleared all 8 `mono-autospace-not-disabled` issues |
| Pass 3 (`v2-pass3`) | 374.1 kB (pass) | 2 | 0.0426 | 15.0 px | Keeping `lastTarget` mounted during `DetailModal` close fade eliminated all 12 `cls-over-budget` violations; exact rect log proved `padding-right` double-compensated `scrollbar-gutter: stable` |
| Pass 4 (`v2-pass4`) | 374.1 kB (pass) | 0 | 0.0426 | 0.0 px | Removed redundant `padding-right` compensation; all 20 screens hit 0 violations; visual review caught card #3 row alignment & NIC Mbps column stagger in `EnginesView` |
| Pass 5 (`v2-pass5`) | 374.1 kB (pass) | 0 | 0.0426 | 0.0 px | Aligned all 3 engine card metadata blocks and fixed NIC badge width so Mbps figures stack in a crisp column; visual re-check clean in Dark & Light modes |

## Guardrails Checked

- `crates/lighting-arrs/web-dist/*.gz`: 344.4 kB → 374.1 kB (`<= 410 kB` approved guardrail, +29.7 kB for full Simplified Chinese BudouX segmentation).
- `consoleErrors`: 0, `pageErrors`: 0, in-viewport `brokenImgs`: 0, `overflowPx`: 0 across all 20 screens.
- `node scripts/check-web.mjs`: PASS (5 upload cap presets, `embeddedRqbit` first option, `isProwlarrRunning` wake guard intact).
- Rust workspace (`cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace`, `librqbit` MSE tests): verified alongside final pass.
