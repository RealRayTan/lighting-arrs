#!/usr/bin/env node
/**
 * Zero-dependency Chrome Headless CDP UI verifier & screenshotter for LightingArrs.
 * Enforces every machine-checkable rule in PRINCIPLES.md & GOALS.md across
 * Dark/Light themes, 1440x900 & 1024x768 viewports, all 4 views, and all 3 main modals.
 *
 * Usage:
 *   node scripts/verify-ui.mjs [--out <dir>] [--export-docs-screenshots] [--dist]
 */
import { spawn } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { startFixtureServer } from './ui-fixture-server.mjs';

const repoRoot = resolve(import.meta.dirname, '..');

function parseArgs() {
  const args = process.argv.slice(2);
  const outIdx = args.indexOf('--out');
  const outDir = outIdx !== -1 && args[outIdx + 1]
    ? resolve(args[outIdx + 1])
    : resolve(tmpdir(), 'lighting-arrs-verify-ui');
  return {
    outDir,
    exportDocs: args.includes('--export-docs-screenshots'),
    useDist: args.includes('--dist'),
  };
}

function findBrowser() {
  const candidates = [
    process.env.CHROME_PATH,
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
  ].filter(Boolean);
  for (const c of candidates) {
    if (existsSync(c)) return c;
  }
  throw new Error('Could not find local Chrome or Edge binary. Set CHROME_PATH.');
}

async function launchChrome(browserPath) {
  const userDataDir = mkdtempSync(resolve(tmpdir(), 'lighting-arrs-cdp-'));
  const proc = spawn(
    browserPath,
    [
      '--headless=new',
      '--remote-debugging-port=0',
      '--no-first-run',
      '--no-default-browser-check',
      '--disable-background-networking',
      '--disable-extensions',
      '--enable-webgl',
      '--ignore-gpu-blocklist',
      '--window-size=1440,900',
      `--user-data-dir=${userDataDir}`,
      'about:blank',
    ],
    { stdio: ['ignore', 'pipe', 'pipe'] },
  );

  const wsUrl = await new Promise((resolveUrl, reject) => {
    let stderr = '';
    const timer = setTimeout(() => reject(new Error(`Chrome CDP startup timed out. stderr:\n${stderr}`)), 15000);
    proc.stderr.on('data', (chunk) => {
      stderr += chunk.toString('utf8');
      const m = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (m) {
        clearTimeout(timer);
        resolveUrl(m[1]);
      }
    });
    proc.once('exit', (code) => {
      clearTimeout(timer);
      reject(new Error(`Chrome exited early (${code}). stderr:\n${stderr}`));
    });
  });

  const baseHttp = wsUrl.replace(/^ws:/, 'http:').replace(/\/devtools\/browser\/.*$/, '');
  const targets = await fetch(`${baseHttp}/json/list`).then((r) => r.json());
  const pageTarget = targets.find((t) => t.type === 'page') || targets[0];
  if (!pageTarget?.webSocketDebuggerUrl) {
    throw new Error('No page CDP target found.');
  }

  return {
    pageWsUrl: pageTarget.webSocketDebuggerUrl,
    close: async () => {
      try { proc.kill('SIGTERM'); } catch {}
      await new Promise((r) => setTimeout(r, 250));
      try { rmSync(userDataDir, { recursive: true, force: true }); } catch {}
    },
  };
}

class CdpClient {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.seq = 0;
    this.pending = new Map();
    this.listeners = new Map();
  }

  connect() {
    return new Promise((resolveConn, reject) => {
      this.ws = new WebSocket(this.wsUrl);
      this.ws.addEventListener('open', () => resolveConn());
      this.ws.addEventListener('error', (ev) => reject(new Error(`CDP WS error: ${ev.message || ev}`)));
      this.ws.addEventListener('message', (ev) => {
        const msg = JSON.parse(String(ev.data));
        if (msg.id && this.pending.has(msg.id)) {
          const { resolve: ok, reject: fail } = this.pending.get(msg.id);
          this.pending.delete(msg.id);
          if (msg.error) fail(new Error(`CDP ${msg.error.code}: ${msg.error.message}`));
          else ok(msg.result);
        } else if (msg.method) {
          for (const fn of this.listeners.get(msg.method) || []) fn(msg.params);
        }
      });
    });
  }

  on(method, fn) {
    if (!this.listeners.has(method)) this.listeners.set(method, []);
    this.listeners.get(method).push(fn);
  }

  send(method, params = {}) {
    const id = ++this.seq;
    return new Promise((resolveCmd, rejectCmd) => {
      this.pending.set(id, { resolve: resolveCmd, reject: rejectCmd });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async eval(expression) {
    const res = await this.send('Runtime.evaluate', {
      expression: `(async () => { ${expression} })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error(res.exceptionDetails.exception?.description || res.exceptionDetails.text || 'JS eval exception');
    }
    return res.result?.value;
  }

  close() {
    try { this.ws?.close(); } catch {}
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function measureBundleGz() {
  const dir = resolve(repoRoot, 'crates/lighting-arrs/web-dist');
  const files = ['index.html.gz', 'app.css.gz', 'app.js.gz'];
  let totalBytes = 0;
  const parts = {};
  for (const f of files) {
    const p = resolve(dir, f);
    const sz = existsSync(p) ? statSync(p).size : 0;
    parts[f] = sz;
    totalBytes += sz;
  }
  return { totalBytes, totalKB: Number((totalBytes / 1024).toFixed(1)), parts };
}

/**
 * In-page probe function injected into Chrome to evaluate every Principle rule on the active screen.
 */
const PAGE_PROBE_SRC = `
  const colorCanvas = document.createElement('canvas');
  colorCanvas.width = 1;
  colorCanvas.height = 1;
  const colorCtx = colorCanvas.getContext('2d', { willReadFrequently: true });
  const parseRgba = (str) => {
    if (!str || str === 'transparent' || str === 'none') return [0, 0, 0, 0];
    colorCtx.clearRect(0, 0, 1, 1);
    colorCtx.fillStyle = 'rgba(0,0,0,0)';
    colorCtx.fillStyle = str;
    colorCtx.fillRect(0, 0, 1, 1);
    const d = colorCtx.getImageData(0, 0, 1, 1).data;
    return [d[0], d[1], d[2], d[3] / 255];
  };
  const relLum = ([r, g, b]) => {
    const f = (c) => {
      const s = c / 255;
      return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    };
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
  };
  const contrastRatio = (fg, bg) => {
    if (!fg || !bg) return null;
    const L1 = relLum(fg);
    const L2 = relLum(bg);
    return (Math.max(L1, L2) + 0.05) / (Math.min(L1, L2) + 0.05);
  };
  const compositeOver = (fg, bg) => {
    const a = fg[3];
    return [
      fg[0] * a + bg[0] * (1 - a),
      fg[1] * a + bg[1] * (1 - a),
      fg[2] * a + bg[2] * (1 - a),
      1,
    ];
  };
  const effectiveBg = (el) => {
    const stack = [];
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const c = parseRgba(getComputedStyle(cur).backgroundColor);
      if (c && c[3] > 0.01) stack.push(c);
      cur = cur.parentElement;
    }
    const isDark = document.documentElement.classList.contains('dark');
    let base = isDark ? [0, 0, 0, 1] : [242, 244, 247, 1];
    for (let i = stack.length - 1; i >= 0; i -= 1) {
      base = compositeOver(stack[i], base);
    }
    return base;
  };
  const effectiveFg = (el, bg) => {
    const raw = parseRgba(getComputedStyle(el).color);
    if (!raw) return null;
    let op = 1;
    let cur = el;
    while (cur && cur.nodeType === 1) {
      op *= parseFloat(getComputedStyle(cur).opacity || '1');
      cur = cur.parentElement;
    }
    return compositeOver([raw[0], raw[1], raw[2], raw[3] * op], bg);
  };
  const isVisible = (el) => {
    if (!el) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return false;
    const cs = getComputedStyle(el);
    return cs.display !== 'none' && cs.visibility !== 'hidden' && parseFloat(cs.opacity) > 0.05;
  };

  const issues = [];
  const metrics = {};

  // 1. WebGL2 active check
  const glCanvases = Array.from(document.querySelectorAll('canvas'));
  metrics.webglCanvases = glCanvases.length;

  // 2. Overflow & broken images
  const overflowPx = Math.max(0, document.documentElement.scrollWidth - window.innerWidth);
  metrics.overflowPx = overflowPx;
  if (overflowPx > 2) issues.push({ principle: 'P5', code: 'horizontal-overflow', detail: 'scrollWidth exceeds innerWidth by ' + overflowPx + 'px' });

  const isInViewport = (el) => {
    if (!isVisible(el)) return false;
    const r = el.getBoundingClientRect();
    return r.bottom > 0 && r.top < window.innerHeight && r.right > 0 && r.left < window.innerWidth;
  };

  const brokenImgs = Array.from(document.querySelectorAll('img')).filter((img) => {
    if (!isInViewport(img)) return false;
    return !img.complete || img.naturalWidth === 0;
  }).map((img) => img.getAttribute('src'));
  metrics.brokenImgs = brokenImgs.length;
  if (brokenImgs.length > 0) issues.push({ principle: 'P1', code: 'broken-images', detail: brokenImgs.slice(0, 3).join(', ') });

  // 3. P3: FloatingHeader left/right glass tone parity + icon strokeWidth
  const headerHosts = Array.from(document.querySelectorAll('header [data-glass-host]')).filter(isVisible);
  const tones = headerHosts.map((el) => el.getAttribute('data-glass-tone') || 'unset');
  metrics.headerTones = tones;
  if (tones.length >= 2 && new Set(tones).size > 1) {
    issues.push({ principle: 'P3', code: 'header-tone-mismatch', detail: 'Header left/right data-glass-tone diverged: ' + tones.join(' vs ') });
  }

  const headerSvgs = Array.from(document.querySelectorAll('header svg')).filter(isVisible);
  const thinHeaderIcons = headerSvgs
    .map((svg) => parseFloat(getComputedStyle(svg).strokeWidth || svg.getAttribute('stroke-width') || '2'))
    .filter((sw) => sw < 2.15);
  metrics.thinHeaderIcons = thinHeaderIcons.length;
  if (thinHeaderIcons.length > 0) {
    issues.push({ principle: 'P3', code: 'thin-clear-glass-icon', detail: thinHeaderIcons.length + ' header icons have strokeWidth < 2.15' });
  }

  // 4. P3: GlassSlideToConfirm label contrast (if visible on screen)
  const slideLabels = Array.from(document.querySelectorAll('[data-glass-slide="label"]')).filter(isVisible);
  for (const lbl of slideLabels) {
    const track = lbl.closest('[role="slider"]') || lbl.parentElement;
    const bed = track?.querySelector('[data-glass-slide="bed"]') || track;
    const bg = effectiveBg(bed);
    const textNodeEl = lbl.querySelector('span') || lbl;
    const fg = effectiveFg(textNodeEl, bg);
    const cr = contrastRatio(fg, bg);
    metrics.slideLabelContrast = cr ? Number(cr.toFixed(2)) : null;
    if (cr !== null && cr < 3.0) {
      issues.push({ principle: 'P3', code: 'low-slide-contrast', detail: 'SlideToConfirm label contrast ' + cr.toFixed(2) + ':1 (< 3.0:1)' });
    }
  }

  // 5. P3: Primary H1 heading contrast
  const h1 = Array.from(document.querySelectorAll('h1')).find(isVisible);
  if (h1) {
    const bg = effectiveBg(h1);
    const fg = effectiveFg(h1, bg);
    const cr = contrastRatio(fg, bg);
    metrics.h1Contrast = cr ? Number(cr.toFixed(2)) : null;
    if (cr !== null && cr < 4.5) {
      issues.push({ principle: 'P3', code: 'low-h1-contrast', detail: 'H1 contrast ' + cr.toFixed(2) + ':1 (< 4.5:1)' });
    }
  }

  // 6. P4: Faux-Glass Modal Shell detection (WebGL2 GlassCard completely occluded by opaque inner slab)
  const openDialogs = Array.from(document.querySelectorAll('[role="dialog"], dialog[open]')).filter(isVisible);
  metrics.openDialogs = openDialogs.length;
  for (const dlg of openDialogs) {
    const glassHost = dlg.matches('[data-glass-host]') ? dlg : dlg.querySelector(':scope > [data-glass-host]');
    if (glassHost) {
      const hostRect = glassHost.getBoundingClientRect();
      const children = Array.from(glassHost.children).filter((c) => c.tagName !== 'CANVAS' && c.tagName !== 'SPAN' && isVisible(c));
      for (const ch of children) {
        const chRect = ch.getBoundingClientRect();
        const coverW = chRect.width / Math.max(1, hostRect.width);
        const coverH = chRect.height / Math.max(1, hostRect.height);
        const bg = parseRgba(getComputedStyle(ch).backgroundColor);
        if (coverW > 0.92 && coverH > 0.92 && bg && bg[3] >= 0.90) {
          issues.push({
            principle: 'P4',
            code: 'faux-glass-modal-shell',
            detail: 'Opaque inner slab (alpha=' + bg[3].toFixed(2) + ') occludes WebGL2 GlassDialogContent shell',
          });
        }
      }
    }
  }

  // 6b. P5: Check select chevron doesn't overflow button right edge
  const modalSelects = Array.from(document.querySelectorAll('[role="dialog"] [role="combobox"], dialog[open] [role="combobox"]')).filter(isVisible);
  for (const sel of modalSelects) {
    const sr = sel.getBoundingClientRect();
    const svgs = Array.from(sel.querySelectorAll('svg')).filter(isVisible);
    for (const s of svgs) {
      const r = s.getBoundingClientRect();
      if (r.right > sr.right + 1) {
        issues.push({ principle: 'P5', code: 'select-icon-overflow', detail: 'Select chevron overflows button right edge by ' + (r.right - sr.right).toFixed(1) + 'px' });
      }
    }
  }

  // 7. View-specific structural & geometric probes
  if (STATE_KIND.startsWith('discover')) {
    const heroMetaPills = document.querySelectorAll('.lg-chip-meta').length;
    metrics.heroMetaPills = heroMetaPills;
    if (heroMetaPills > 1) {
      issues.push({ principle: 'P4', code: 'hero-meta-pill-spam', detail: heroMetaPills + ' read-only .lg-chip-meta glass pills in Hero (max 1)' });
    }
    // Check standalone round GlassButtons beside Hero GlassTabs
    const heroSection = document.querySelector('main section');
    const heroTabs = heroSection?.querySelector('[aria-label="切换推荐影片"]');
    if (heroTabs && heroTabs.parentElement) {
      const standaloneGlassBtns = Array.from(heroTabs.parentElement.children).filter(
        (el) => el.tagName === 'BUTTON' && el.hasAttribute('data-glass-host'),
      );
      metrics.heroStandaloneGlassBtns = standaloneGlassBtns.length;
      if (standaloneGlassBtns.length > 1) {
        issues.push({ principle: 'P5', code: 'split-hero-controls', detail: standaloneGlassBtns.length + ' separate circular GlassButtons beside Hero tabs (should share 1 GlassButtonGroup)' });
      }
    }
  }

  if (STATE_KIND.startsWith('downloads')) {
    // Check if telemetry metrics are split into 3 separate bordered cards
    const telemetryGrid = Array.from(document.querySelectorAll('main section > div')).find(
      (el) => el.textContent && el.textContent.includes('实时下行') && el.textContent.includes('实时上行') && el.textContent.includes('速率趋势'),
    );
    if (telemetryGrid) {
      const directCards = Array.from(telemetryGrid.children).filter((ch) => {
        const cs = getComputedStyle(ch);
        const br = parseFloat(cs.borderTopLeftRadius || '0');
        const bw = parseFloat(cs.borderTopWidth || '0');
        return br >= 16 && bw >= 1;
      });
      metrics.telemetryBoxedCards = directCards.length;
      if (directCards.length > 1) {
        issues.push({ principle: 'P4', code: 'downloads-bento-telemetry', detail: directCards.length + ' separate bordered Bento cards for unified telemetry' });
      }
      // Check horizontal multi-column alignment at >= 1024px
      const downEl = Array.from(telemetryGrid.querySelectorAll('*')).find((e) => e.children.length === 0 && e.textContent?.trim() === '实时下行');
      const upEl = Array.from(telemetryGrid.querySelectorAll('*')).find((e) => e.children.length === 0 && e.textContent?.includes('实时上行'));
      if (downEl && upEl && window.innerWidth >= 1024) {
        const yDelta = Math.abs(downEl.getBoundingClientRect().top - upEl.getBoundingClientRect().top);
        metrics.telemetryRowYDelta = Number(yDelta.toFixed(1));
        if (yDelta > 4) {
          issues.push({ principle: 'P4', code: 'downloads-telemetry-stacked', detail: 'Down/Up telemetry stacked vertically at ' + window.innerWidth + 'px (yDelta=' + yDelta.toFixed(1) + 'px)' });
        }
      }
    }
    // Check bottom dock concentric corners vs inner GlassTabs
    const dock = document.querySelector('footer[aria-label="引擎状态栏"] > div');
    const dockTabs = dock?.querySelector('[aria-label="防 PCDN 上传限速"]');
    if (dock && dockTabs && isVisible(dock)) {
      const dockR = parseFloat(getComputedStyle(dock).borderTopRightRadius || '0');
      const tabR = Math.min(dockTabs.getBoundingClientRect().height / 2, parseFloat(getComputedStyle(dockTabs).borderTopRightRadius || '0'));
      const padY = (dock.getBoundingClientRect().height - dockTabs.getBoundingClientRect().height) / 2;
      const err = Math.max(0, (tabR + padY) - dockR);
      metrics.dockCornerErr = Number(err.toFixed(1));
      if (err > 3 && dock.getBoundingClientRect().height < 72) {
        issues.push({ principle: 'P5', code: 'dock-non-concentric', detail: 'Bottom dock outer radius ' + dockR.toFixed(1) + 'px < inner pill+pad ' + (tabR + padY).toFixed(1) + 'px' });
      }
      // P4 (033): no box-in-box bordered normal disk chips inside bordered dock
      const borderedDiskChips = Array.from(dock.querySelectorAll('span[title]')).filter((sp) => {
        const cs = getComputedStyle(sp);
        return parseFloat(cs.borderTopWidth || '0') >= 1 && !sp.className.includes('red-') && !sp.className.includes('amber-');
      });
      metrics.dockNestedBorders = borderedDiskChips.length;
      if (borderedDiskChips.length > 0) {
        issues.push({ principle: 'P4', code: 'dock-nested-border', detail: borderedDiskChips.length + ' normal disk chip(s) add an extra border inside the bordered dock pill' });
      }
    }
    // P5 (033) & P6 (028): Active downloads Peers table right-aligned numbers & reserved progress ch width
    if (STATE_KIND === 'downloads-active') {
      const peersTable = document.querySelector('main table');
      if (peersTable && isVisible(peersTable)) {
        const ths = Array.from(peersTable.querySelectorAll('thead th'));
        const numColIdxs = ths
          .map((th, i) => ({ i, txt: (th.textContent || '').trim() }))
          .filter((x) => x.txt.includes('已拉取') || x.txt.includes('已上传'))
          .map((x) => x.i);
        let leftAlignedNumCells = 0;
        for (const colIdx of numColIdxs) {
          if (getComputedStyle(ths[colIdx]).textAlign !== 'right') leftAlignedNumCells++;
          for (const tr of Array.from(peersTable.querySelectorAll('tbody tr'))) {
            const td = tr.children[colIdx];
            if (td && getComputedStyle(td).textAlign !== 'right') leftAlignedNumCells++;
          }
        }
        metrics.peersLeftAlignedNumCells = leftAlignedNumCells;
        if (leftAlignedNumCells > 0) {
          issues.push({ principle: 'P5', code: 'table-number-left-aligned', detail: leftAlignedNumCells + ' numeric header/cell(s) in Peers table are not right-aligned' });
        }
      }
      // Check task progress percentage has reserved min-width and tabular-nums
      const pctSpan = Array.from(document.querySelectorAll('main article span')).find((s) => /^\d+\.\d%$/.test((s.textContent || '').trim()) && isVisible(s));
      if (pctSpan) {
        const cs = getComputedStyle(pctSpan);
        const minW = parseFloat(cs.minWidth) || 0;
        metrics.taskPctMinWidth = Number(minW.toFixed(1));
        if (minW < 30 || !cs.fontVariantNumeric.includes('tabular-nums')) {
          issues.push({ principle: 'P6', code: 'dynamic-number-unreserved-width', detail: 'Task progress percentage lacks tabular-nums or reserved min-width (minWidth=' + minW.toFixed(1) + 'px)' });
        }
      }
    }
  }

  if (STATE_KIND === 'engines') {
    // Check non-interactive virtual NIC boxed cards
    const nicSection = Array.from(document.querySelectorAll('main section section')).find(
      (s) => s.textContent && s.textContent.includes('网卡绑定'),
    );
    if (nicSection) {
      const virtualBoxes = Array.from(nicSection.querySelectorAll('div')).filter((d) => {
        if (!d.textContent?.includes('虚拟 / TUN') || d.querySelectorAll('div').length > 4) return false;
        const cs = getComputedStyle(d);
        return parseFloat(cs.borderTopWidth || '0') >= 1 && parseFloat(cs.borderTopLeftRadius || '0') >= 10 && !d.querySelector('button');
      });
      metrics.virtualNicBoxCards = virtualBoxes.length;
      if (virtualBoxes.length > 0) {
        issues.push({ principle: 'P4', code: 'virtual-nic-boxed-cards', detail: virtualBoxes.length + ' non-interactive virtual NICs wrapped in bordered sub-cards' });
      }
    }
    // Check log <pre> concentric corners against its card container
    const logPre = document.querySelector('main pre');
    if (logPre && isVisible(logPre)) {
      const parentCard = logPre.closest('section');
      if (parentCard) {
        const outR = parseFloat(getComputedStyle(parentCard).borderBottomLeftRadius || '0');
        const inR = parseFloat(getComputedStyle(logPre).borderBottomLeftRadius || '0');
        const pad = parseFloat(getComputedStyle(parentCard).paddingBottom || '0');
        if (outR >= 12) {
          const expected = Math.max(4, outR - pad);
          const err = Math.abs(inR - expected);
          metrics.logCornerErr = Number(err.toFixed(1));
          if (err > 3) {
            issues.push({ principle: 'P5', code: 'log-non-concentric', detail: 'Log <pre> radius ' + inR + 'px vs concentric target ' + expected + 'px (outer=' + outR + ', pad=' + pad + ')' });
          }
        }
      }
    }
  }

  if (STATE_KIND === 'search') {
    const rawPillSelects = document.querySelectorAll('select.lg-pill-btn').length;
    metrics.rawPillSelects = rawPillSelects;
    if (rawPillSelects > 0) {
      issues.push({ principle: 'P5', code: 'raw-select-styled-as-pill', detail: rawPillSelects + ' native <select> styled as .lg-pill-btn' });
    }
  }

  if (STATE_KIND === 'modal-detail') {
    const closeBtn = document.querySelector('[aria-label="关闭详情"]');
    const panel = closeBtn?.closest('[data-detail-surface], [role="dialog"], dialog[open]');
    if (closeBtn && panel && isVisible(closeBtn)) {
      const btnRect = closeBtn.getBoundingClientRect();
      const panelRect = panel.getBoundingClientRect();
      const outR = parseFloat(getComputedStyle(panel).borderTopRightRadius || '0');
      const btnR = btnRect.width / 2;
      const inset = Math.min(panelRect.right - btnRect.right, btnRect.top - panelRect.top);
      const err = Math.abs((btnR + inset) - outR);
      metrics.detailCloseCornerErr = Number(err.toFixed(1));
      if (err > 3) {
        issues.push({ principle: 'P5', code: 'detail-close-non-concentric', detail: 'Close button (r=' + btnR.toFixed(1) + ' + inset=' + inset.toFixed(1) + ') != modal radius ' + outR.toFixed(1) });
      }
      // P6 (028): Detail logo image must sit inside a height-reserved slot
      const detailLogo = panel.querySelector('img[src*="/api/tmdb/img"][src$=".png"]');
      if (detailLogo && isVisible(detailLogo)) {
        const slot = detailLogo.parentElement;
        const slotH = slot ? parseFloat(getComputedStyle(slot).minHeight || '0') : 0;
        const fixedH = slot ? parseFloat(getComputedStyle(slot).height || '0') : 0;
        const reserved = (slot && slot.hasAttribute('data-logo-slot')) || slotH >= 48 || (slot && slot.children.length === 1 && fixedH >= 48 && slot.className.includes('h-'));
        if (!reserved) {
          issues.push({ principle: 'P6', code: 'logo-unreserved-slot', detail: 'Detail modal title logo image lacks a height-reserved container slot' });
        }
      }
      // P7 (007): Long Chinese synopsis paragraph in DetailModal should be justified
      const longZhParas = Array.from(panel.querySelectorAll('p')).filter((p) => isVisible(p) && ((p.textContent || '').match(/[\u4e00-\u9fff]/g) || []).length >= 30);
      for (const p of longZhParas) {
        if (getComputedStyle(p).textAlign !== 'justify') {
          issues.push({ principle: 'P7', code: 'detail-zh-prose-not-justified', detail: 'DetailModal long Chinese synopsis/biography should use text-align: justify' });
          break;
        }
      }
    }
  }

  if (STATE_KIND === 'modal-settings') {
    const form = document.querySelector('[role="dialog"] form, dialog[open] form');
    if (form) {
      const twoColRows = Array.from(form.querySelectorAll('.sm\\\\:grid-cols-2'));
      let maxHDelta = 0;
      let maxRDelta = 0;
      let maxYDelta = 0;
      for (const row of twoColRows) {
        const controls = Array.from(row.children).map((col) => col.querySelector('input, button[role="combobox"], [role="combobox"], select')).filter(Boolean);
        if (controls.length === 2) {
          const r0 = controls[0].getBoundingClientRect();
          const r1 = controls[1].getBoundingClientRect();
          const hD = Math.abs(r0.height - r1.height);
          const yD = Math.abs(r0.top - r1.top);
          const rad0 = Math.min(r0.height / 2, parseFloat(getComputedStyle(controls[0]).borderTopLeftRadius || '0'));
          const rad1 = Math.min(r1.height / 2, parseFloat(getComputedStyle(controls[1]).borderTopLeftRadius || '0'));
          const radD = Math.abs(rad0 - rad1);
          maxHDelta = Math.max(maxHDelta, hD);
          maxYDelta = Math.max(maxYDelta, yD);
          maxRDelta = Math.max(maxRDelta, radD);
        }
      }
      metrics.settingsRowMaxHDelta = Number(maxHDelta.toFixed(1));
      metrics.settingsRowMaxYDelta = Number(maxYDelta.toFixed(1));
      metrics.settingsRowMaxRDelta = Number(maxRDelta.toFixed(1));
      if (maxHDelta > 1.5 || maxYDelta > 2.5 || maxRDelta > 4) {
        issues.push({
          principle: 'P5',
          code: 'settings-row-misaligned',
          detail: '2-col row delta: height=' + maxHDelta.toFixed(1) + 'px, topY=' + maxYDelta.toFixed(1) + 'px, radius=' + maxRDelta.toFixed(1) + 'px',
        });
      }
      // P4 (033): non-input read-only / switch panels inside modal should use pale fill, not outer borders
      const nestedBorderPanels = Array.from(form.querySelectorAll('div')).filter((d) => {
        if (!isVisible(d)) return false;
        const cs = getComputedStyle(d);
        const bw = parseFloat(cs.borderTopWidth || '0');
        const br = parseFloat(cs.borderTopLeftRadius || '0');
        if (bw < 1 || br < 8) return false;
        if (d.querySelector('input, [role="combobox"], select')) return false;
        return (d.textContent || '').includes('开机自启') || (d.textContent || '').includes('已用');
      });
      metrics.settingsNestedBorders = nestedBorderPanels.length;
      if (nestedBorderPanels.length > 0) {
        issues.push({ principle: 'P4', code: 'modal-nested-non-input-border', detail: nestedBorderPanels.length + ' read-only/switch block(s) in SettingsModal use an extra border instead of pale fill' });
      }
    }
  }

  // 8. P6 (028) & P7 (007): Global Layout Stability & Modern CJK-Latin Typography checks
  if (STATE_KIND.startsWith('discover')) {
    const heroLogo = document.querySelector('main img[src*="/api/tmdb/img"][src$=".png"]');
    if (heroLogo && isVisible(heroLogo)) {
      const slot = heroLogo.parentElement;
      const reserved = slot && slot.hasAttribute('data-logo-slot');
      if (!reserved) {
        issues.push({ principle: 'P6', code: 'logo-unreserved-slot', detail: 'Discover Hero title logo image lacks a height-reserved [data-logo-slot] container' });
      }
    }
  }

  // P6: html scrollbar-gutter: stable
  const gutter = getComputedStyle(document.documentElement).scrollbarGutter || '';
  metrics.scrollbarGutter = gutter;
  if (!gutter.includes('stable')) {
    issues.push({ principle: 'P6', code: 'scrollbar-gutter-missing', detail: 'html scrollbar-gutter is "' + gutter + '" (expected stable)' });
  }

  // P6: Cumulative Layout Shift (CLS)
  const clsVal = typeof window.__laClsTotal === 'number' ? window.__laClsTotal : 0;
  metrics.cls = Number(clsVal.toFixed(4));
  if (Array.isArray(window.__laClsLog) && window.__laClsLog.length > 0) {
    metrics.clsTopSources = window.__laClsLog.slice(0, 5);
  }
  if (clsVal > 0.05) {
    issues.push({ principle: 'P6', code: 'cls-over-budget', detail: 'Cumulative Layout Shift ' + clsVal.toFixed(4) + ' > 0.05 (' + JSON.stringify((window.__laClsLog || []).slice(0, 2)) + ')' });
  }

  // P7: Global typography switches (text-wrap: balance on h1-h3, text-wrap: pretty on p)
  const unbalancedHeadings = Array.from(document.querySelectorAll('h1, h2, h3')).filter((el) => {
    if (!isVisible(el)) return false;
    return getComputedStyle(el).textWrap !== 'balance';
  });
  metrics.unbalancedHeadings = unbalancedHeadings.length;
  if (unbalancedHeadings.length > 0) {
    issues.push({ principle: 'P7', code: 'heading-no-balance', detail: unbalancedHeadings.length + ' visible heading(s) missing text-wrap: balance' });
  }

  const unprettyParagraphs = Array.from(document.querySelectorAll('p')).filter((el) => {
    if (!isVisible(el)) return false;
    return getComputedStyle(el).textWrap !== 'pretty';
  });
  metrics.unprettyParagraphs = unprettyParagraphs.length;
  if (unprettyParagraphs.length > 0) {
    issues.push({ principle: 'P7', code: 'paragraph-no-pretty', detail: unprettyParagraphs.length + ' visible <p> element(s) missing text-wrap: pretty' });
  }

  // P7: :lang(zh) text-autospace & text-spacing-trim (when supported by current Chromium)
  const docLang = document.documentElement.getAttribute('lang') || '';
  if (!docLang.toLowerCase().startsWith('zh')) {
    issues.push({ principle: 'P7', code: 'missing-zh-lang', detail: 'html lang is "' + docLang + '"' });
  }
  if (CSS.supports('text-autospace', 'normal')) {
    const bodyAuto = getComputedStyle(document.body).getPropertyValue('text-autospace').trim();
    metrics.bodyTextAutospace = bodyAuto;
    if (bodyAuto !== 'normal') {
      issues.push({ principle: 'P7', code: 'zh-missing-autospace', detail: 'body text-autospace is "' + bodyAuto + '" (expected normal)' });
    }
    const monoEl = Array.from(document.querySelectorAll('pre, code, input')).find(isVisible);
    if (monoEl) {
      const monoAuto = getComputedStyle(monoEl).getPropertyValue('text-autospace').trim();
      if (monoAuto === 'normal') {
        issues.push({ principle: 'P7', code: 'mono-autospace-not-disabled', detail: monoEl.tagName.toLowerCase() + ' inherits text-autospace: normal (should be no-autospace)' });
      }
    }
  }
  if (CSS.supports('text-spacing-trim', 'trim-start')) {
    const bodyTrim = getComputedStyle(document.body).getPropertyValue('text-spacing-trim').trim();
    metrics.bodyTextSpacingTrim = bodyTrim;
    if (bodyTrim !== 'trim-start') {
      issues.push({ principle: 'P7', code: 'zh-missing-spacing-trim', detail: 'body text-spacing-trim is "' + bodyTrim + '" (expected trim-start)' });
    }
  }

  // P7: body should NOT force tabular-nums globally onto running prose
  const bodyFvn = getComputedStyle(document.body).fontVariantNumeric || '';
  metrics.bodyFontVariantNumeric = bodyFvn;
  if (bodyFvn.includes('tabular-nums')) {
    issues.push({ principle: 'P7', code: 'body-forces-tabular-nums', detail: 'document.body forces tabular-nums globally onto running prose' });
  }

  // P7: .lg-pill-btn must stay single-line (white-space: nowrap)
  const wrappingPills = Array.from(document.querySelectorAll('.lg-pill-btn')).filter((el) => {
    if (!isVisible(el)) return false;
    return getComputedStyle(el).whiteSpace !== 'nowrap';
  });
  metrics.wrappingPills = wrappingPills.length;
  if (wrappingPills.length > 0) {
    issues.push({ principle: 'P7', code: 'pill-missing-nowrap', detail: wrappingPills.length + ' .lg-pill-btn element(s) missing white-space: nowrap' });
  }

  // P7: Ban word-break: break-all and line-break: anywhere (kills Chinese 避头尾)
  const kinsokuBreakers = Array.from(document.querySelectorAll('main *, [role="dialog"] *, dialog[open] *')).filter((el) => {
    if (!isVisible(el)) return false;
    const cs = getComputedStyle(el);
    return cs.wordBreak === 'break-all' || cs.lineBreak === 'anywhere';
  });
  metrics.kinsokuBreakers = kinsokuBreakers.length;
  if (kinsokuBreakers.length > 0) {
    issues.push({ principle: 'P7', code: 'break-all-kills-kinsoku', detail: kinsokuBreakers.length + ' visible element(s) use word-break: break-all or line-break: anywhere' });
  }

  // P7: BudouX word-break on Chinese headings (h1, h2 with >= 4 CJK chars)
  const zhHeadings = Array.from(document.querySelectorAll('h1, h2')).filter((h) => {
    if (!isVisible(h)) return false;
    const cjk = ((h.textContent || '').match(/[\u4e00-\u9fff]/g) || []).length;
    return cjk >= 4;
  });
  const missingBudoux = zhHeadings.filter((h) => {
    const cs = getComputedStyle(h);
    const hasWbr = h.querySelectorAll('wbr').length > 0 || h.hasAttribute('data-budoux');
    return !hasWbr || cs.wordBreak !== 'keep-all' || cs.overflowWrap !== 'anywhere';
  });
  metrics.zhHeadingsChecked = zhHeadings.length;
  metrics.zhHeadingsMissingBudoux = missingBudoux.length;
  if (missingBudoux.length > 0) {
    issues.push({ principle: 'P7', code: 'budoux-heading-missing', detail: missingBudoux.length + '/' + zhHeadings.length + ' Chinese heading(s) missing BudouX wbr + word-break: keep-all' });
  }

  // P7: Flex truncated items that actually overflow must expose title tooltip
  const truncatedNoTitle = Array.from(document.querySelectorAll('main *, [role="dialog"] *, dialog[open] *')).filter((el) => {
    if (!isVisible(el)) return false;
    const cs = getComputedStyle(el);
    if (cs.textOverflow !== 'ellipsis') return false;
    if (el.scrollWidth <= el.clientWidth + 1) return false;
    return !el.getAttribute('title') && !el.closest('[title]');
  });
  metrics.truncatedNoTitle = truncatedNoTitle.length;
  if (truncatedNoTitle.length > 0) {
    issues.push({ principle: 'P7', code: 'truncated-text-missing-title', detail: truncatedNoTitle.length + ' ellipsis-truncated element(s) lack a hover title tooltip' });
  }

  return { metrics, issues };
`;

async function setThemeAndReload(cdp, url, theme, width, height) {
  await cdp.send('Emulation.setDeviceMetricsOverride', {
    width,
    height,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await cdp.send('Emulation.setEmulatedMedia', {
    features: [{ name: 'prefers-color-scheme', value: theme }],
  });
  await cdp.send('Page.navigate', { url });
  await sleep(600);
  await cdp.eval(`
    localStorage.setItem('lighting-arrs-theme', ${JSON.stringify(theme)});
    document.documentElement.classList.toggle('dark', ${theme === 'dark'});
    document.documentElement.style.colorScheme = ${JSON.stringify(theme)};
  `);
  await cdp.send('Page.reload', { ignoreCache: true });
  await sleep(1100);
}

async function openSidebarAndClick(cdp, textMatch) {
  await cdp.eval(`
    const trigger = document.getElementById('nav-trigger');
    if (trigger) trigger.click();
  `);
  await sleep(320);
  await cdp.eval(`
    const aside = document.querySelector('aside[aria-label="主导航侧边栏"]');
    const candidates = Array.from(aside.querySelectorAll('button, [role="radio"]'));
    const hit = candidates.find((el) => (el.textContent || '').trim().includes(${JSON.stringify(textMatch)}));
    if (!hit) throw new Error('Sidebar item not found: ' + ${JSON.stringify(textMatch)});
    hit.click();
  `);
  await sleep(750);
}

async function captureAndProbe(cdp, outDir, name, stateKind) {
  await sleep(250);
  const probe = await cdp.eval(`const STATE_KIND = ${JSON.stringify(stateKind)};\n${PAGE_PROBE_SRC}`);
  const shot = await cdp.send('Page.captureScreenshot', { format: 'png' });
  const filePath = resolve(outDir, `${name}.png`);
  writeFileSync(filePath, Buffer.from(shot.data, 'base64'));
  return { name, stateKind, screenshot: filePath, ...probe };
}

async function main() {
  const { outDir, exportDocs, useDist } = parseArgs();
  mkdirSync(outDir, { recursive: true });

  const bundle = measureBundleGz();
  const server = await startFixtureServer({ port: 0, useDist });
  const browserPath = findBrowser();
  const chrome = await launchChrome(browserPath);
  const cdp = new CdpClient(chrome.pageWsUrl);

  const consoleErrors = [];
  const pageErrors = [];
  const results = [];

  try {
    await cdp.connect();
    await cdp.send('Page.enable');
    await cdp.send('Runtime.enable');
    await cdp.send('Log.enable');
    await cdp.send('Page.addScriptToEvaluateOnNewDocument', {
      source: `
        window.__laClsTotal = 0;
        window.__laClsLog = [];
        try {
          new PerformanceObserver((list) => {
            for (const entry of list.getEntries()) {
              if (!entry.hadRecentInput) {
                window.__laClsTotal += entry.value;
                if (entry.value >= 0.005) {
                  const src = (entry.sources || []).slice(0, 2).map((s) => ({
                    el: s.node ? (s.node.tagName + (s.node.id ? '#' + s.node.id : '')) : 'unknown',
                    dx: s.previousRect && s.currentRect ? Math.round(s.currentRect.x - s.previousRect.x) : 0,
                    dy: s.previousRect && s.currentRect ? Math.round(s.currentRect.y - s.previousRect.y) : 0,
                    w0: s.previousRect ? Math.round(s.previousRect.width) : 0,
                    w1: s.currentRect ? Math.round(s.currentRect.width) : 0,
                    h0: s.previousRect ? Math.round(s.previousRect.height) : 0,
                    h1: s.currentRect ? Math.round(s.currentRect.height) : 0,
                  }));
                  window.__laClsLog.push({ v: Number(entry.value.toFixed(4)), src });
                }
              }
            }
          }).observe({ type: 'layout-shift', buffered: true });
        } catch {}
      `,
    });

    cdp.on('Runtime.consoleAPICalled', (ev) => {
      if (ev.type === 'error') {
        consoleErrors.push(ev.args.map((a) => a.value ?? a.description ?? '').join(' '));
      }
    });
    cdp.on('Runtime.exceptionThrown', (ev) => {
      pageErrors.push(ev.exceptionDetails?.exception?.description || ev.exceptionDetails?.text || 'uncaught exception');
    });

    const setFixtureMode = async (mode) => {
      await fetch(`${server.url}/__fixture/state`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ mode }),
      });
    };

    for (const theme of ['dark', 'light']) {
      // --- Desktop 1440x900 full matrix ---
      await setFixtureMode('idle');
      await setThemeAndReload(cdp, server.url, theme, 1440, 900);

      // 1. Discover Hero
      results.push(await captureAndProbe(cdp, outDir, `discover-${theme}-1440`, 'discover'));

      // 2. Discover Scrolled (tests header crossing Hero -> shelves)
      await cdp.eval(`window.scrollTo({ top: 760, behavior: 'instant' }); window.dispatchEvent(new Event('resize'));`);
      await sleep(350);
      results.push(await captureAndProbe(cdp, outDir, `discover-scrolled-${theme}-1440`, 'discover-scrolled'));
      await cdp.eval(`window.scrollTo({ top: 0, behavior: 'instant' });`);
      await sleep(250);

      // 3. DetailModal (click Hero Info or Hero text block) + measure actual main & header horizontal shift on modal open
      const beforeModalRects = await cdp.eval(`
        const html = document.documentElement;
        const m = document.querySelector('main')?.getBoundingClientRect();
        const h = document.querySelector('header > div:last-child')?.getBoundingClientRect();
        return { mainW: m ? m.width : 0, mainL: m ? m.left : 0, hdrR: h ? h.right : 0, style: html.getAttribute('style') || '', padR: getComputedStyle(html).paddingRight };
      `);
      await cdp.eval(`
        const btn = document.querySelector('[aria-label="详情与剧照"]') || document.querySelector('main [role="button"]');
        if (btn) btn.click();
      `);
      await sleep(750);
      const duringModalRects = await cdp.eval(`
        const html = document.documentElement;
        const m = document.querySelector('main')?.getBoundingClientRect();
        const h = document.querySelector('header > div:last-child')?.getBoundingClientRect();
        return { mainW: m ? m.width : 0, mainL: m ? m.left : 0, hdrR: h ? h.right : 0, style: html.getAttribute('style') || '', padR: getComputedStyle(html).paddingRight };
      `);
      const modalWidthShiftPx = Math.max(
        Math.abs(duringModalRects.mainW - beforeModalRects.mainW),
        Math.abs(duringModalRects.mainL - beforeModalRects.mainL),
        Math.abs(duringModalRects.hdrR - beforeModalRects.hdrR),
      );
      const detailRes = await captureAndProbe(cdp, outDir, `modal-detail-${theme}-1440`, 'modal-detail');
      detailRes.metrics.modalOpenWidthShiftPx = Number(modalWidthShiftPx.toFixed(1));
      if (modalWidthShiftPx > 0.5) {
        detailRes.issues.push({
          principle: 'P6',
          code: 'modal-open-horizontal-shift',
          detail: `Opening DetailModal shifted main/header by ${modalWidthShiftPx.toFixed(1)}px (before=${JSON.stringify(beforeModalRects)}, during=${JSON.stringify(duringModalRects)})`,
        });
      }
      results.push(detailRes);
      await cdp.eval(`
        const closeBtn = document.querySelector('[aria-label="关闭详情"]');
        if (closeBtn) closeBtn.click();
      `);
      await sleep(400);

      // 4. SpotlightModal
      await cdp.eval(`document.getElementById('open-spotlight-btn')?.click();`);
      await sleep(450);
      results.push(await captureAndProbe(cdp, outDir, `modal-spotlight-${theme}-1440`, 'modal-spotlight'));
      await cdp.eval(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));`);
      await sleep(400);

      // 5. SettingsModal
      await openSidebarAndClick(cdp, '设置');
      await sleep(350);
      results.push(await captureAndProbe(cdp, outDir, `modal-settings-${theme}-1440`, 'modal-settings'));
      await cdp.eval(`document.querySelector('[aria-label="关闭设置"]')?.click();`);
      await sleep(400);

      // 6. SearchView (trigger search so results & filter bar render)
      await openSidebarAndClick(cdp, '片源搜索');
      await cdp.eval(`
        const input = document.querySelector('main input[type="search"]');
        if (input) {
          const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
          setter.call(input, 'Avengers Doomsday 2026');
          input.dispatchEvent(new Event('input', { bubbles: true }));
          input.form?.requestSubmit();
        }
      `);
      await sleep(650);
      // P6 (028): Interactive filter pill toggle shift check (clicking any toggle pill must NOT shift sibling pills)
      const pillShift = await cdp.eval(`
        const pills = Array.from(document.querySelectorAll('main form .lg-pill-btn'));
        if (pills.length < 2) return { maxShift: 0, tested: false };
        let maxShift = 0;
        for (let idx = 0; idx < Math.min(4, pills.length - 1); idx++) {
          const before = pills.map((p) => p.getBoundingClientRect().left);
          pills[idx].click();
          await new Promise((r) => setTimeout(r, 60));
          const after = pills.map((p) => p.getBoundingClientRect().left);
          pills[idx].click();
          await new Promise((r) => setTimeout(r, 60));
          for (let i = 0; i < before.length; i++) {
            maxShift = Math.max(maxShift, Math.abs(after[i] - before[i]));
          }
        }
        return { maxShift: Number(maxShift.toFixed(2)), tested: true };
      `);
      const searchRes = await captureAndProbe(cdp, outDir, `search-${theme}-1440`, 'search');
      searchRes.metrics.filterPillToggleMaxShiftPx = pillShift.maxShift;
      if (pillShift.tested && pillShift.maxShift > 0.5) {
        searchRes.issues.push({
          principle: 'P6',
          code: 'filter-pill-toggle-shift',
          detail: `Toggling filter pill shifted sibling pills by ${pillShift.maxShift}px (> 0.5px)`,
        });
      }
      results.push(searchRes);

      // 7. DownloadsView (idle)
      await setFixtureMode('idle');
      await openSidebarAndClick(cdp, '下载队列');
      await sleep(450);
      results.push(await captureAndProbe(cdp, outDir, `downloads-idle-${theme}-1440`, 'downloads-idle'));

      // 8. DownloadsView (active + expanded drawer)
      await setFixtureMode('active');
      await cdp.eval(`
        const btns = Array.from(document.querySelectorAll('button'));
        const refresh = btns.find((b) => b.textContent?.trim() === '刷新');
        refresh?.click();
      `);
      await sleep(650);
      await cdp.eval(`
        const taskRow = document.querySelector('main article [role="button"]');
        taskRow?.click();
      `);
      await sleep(650);
      results.push(await captureAndProbe(cdp, outDir, `downloads-active-${theme}-1440`, 'downloads-active'));

      // 9. EnginesView (idle so light-mode slide-to-confirm is visible in rest state)
      await setFixtureMode('idle');
      await openSidebarAndClick(cdp, '引擎');
      await sleep(550);
      results.push(await captureAndProbe(cdp, outDir, `engines-${theme}-1440`, 'engines'));

      // --- Compact 1024x768 stress check (downloads-idle + engines) ---
      await setThemeAndReload(cdp, server.url, theme, 1024, 768);
      await openSidebarAndClick(cdp, '下载队列');
      await sleep(450);
      results.push(await captureAndProbe(cdp, outDir, `downloads-idle-${theme}-1024`, 'downloads-idle'));
    }

    if (exportDocs) {
      const docsDir = resolve(repoRoot, 'docs/screenshots');
      mkdirSync(docsDir, { recursive: true });
      const copies = [
        ['discover-dark-1440.png', 'discover-dark.png'],
        ['modal-detail-dark-1440.png', 'detail-dark.png'],
        ['downloads-idle-dark-1440.png', 'downloads-dark.png'],
        ['engines-light-1440.png', 'engines-light.png'],
      ];
      for (const [srcName, dstName] of copies) {
        const src = resolve(outDir, srcName);
        if (existsSync(src)) copyFileSync(src, resolve(docsDir, dstName));
      }
      console.log('Exported 4 canonical screenshots to docs/screenshots/.');
    }
  } finally {
    cdp.close();
    await chrome.close();
    await server.close();
  }

  // Aggregate summary
  const allIssues = [];
  for (const r of results) {
    for (const iss of r.issues) {
      allIssues.push({ screen: r.name, ...iss });
    }
  }
  if (bundle.totalKB > 410) {
    allIssues.push({ screen: 'bundle', principle: 'P1', code: 'bundle-over-budget', detail: `web-dist/*.gz is ${bundle.totalKB} kB (> 410 kB)` });
  }
  if (consoleErrors.length > 0) {
    allIssues.push({ screen: 'runtime', principle: 'P6', code: 'console-errors', detail: consoleErrors.slice(0, 3).join(' | ') });
  }
  if (pageErrors.length > 0) {
    allIssues.push({ screen: 'runtime', principle: 'P6', code: 'page-errors', detail: pageErrors.slice(0, 3).join(' | ') });
  }

  const report = {
    measuredAt: new Date().toISOString().slice(0, 10),
    outDir,
    bundle,
    screensChecked: results.length,
    consoleErrors,
    pageErrors,
    totalIssues: allIssues.length,
    issuesByCode: allIssues.reduce((acc, i) => {
      acc[i.code] = (acc[i.code] || 0) + 1;
      return acc;
    }, {}),
    issues: allIssues,
    results: results.map(({ screenshot, ...rest }) => ({ ...rest, screenshot })),
  };

  writeFileSync(resolve(outDir, 'report.json'), JSON.stringify(report, null, 2));

  console.log(`\n=== LightingArrs UI Verification Report (${report.measuredAt}) ===`);
  console.log(`Bundle gzipped: ${bundle.totalKB} kB (limit: 410 kB)`);
  console.log(`Screens checked: ${results.length} | Console errors: ${consoleErrors.length} | Page errors: ${pageErrors.length}`);
  console.log(`Total principle violations: ${allIssues.length}`);
  if (allIssues.length > 0) {
    console.log('\nViolations by code:');
    for (const [code, count] of Object.entries(report.issuesByCode)) {
      console.log(`  - ${code}: ${count}`);
    }
    console.log('\nDetailed violations:');
    for (const iss of allIssues) {
      console.log(`  [${iss.principle}] ${iss.screen} :: ${iss.code} — ${iss.detail}`);
    }
  } else {
    console.log('ALL PRINCIPLE PROBES PASSED (0 violations).');
  }
  console.log(`\nScreenshots & report.json saved to: ${outDir}`);

  process.exit(allIssues.length > 0 ? 1 : 0);
}

main().catch((err) => {
  console.error('verify-ui failed:', err);
  process.exit(2);
});
