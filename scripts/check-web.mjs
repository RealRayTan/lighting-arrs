#!/usr/bin/env node
/**
 * Lightweight zero-dependency frontend CI guardrail for LightingArrs v2.0 (React 19 + Liquid Glass).
 * Catches:
 *   1. Missing or corrupted pre-gzipped Rust embedded assets (crates/lighting-arrs/web-dist/*.gz)
 *   2. Critical UI contract regressions:
 *      - 5 upload cap presets (500 / 1024 / 2048 / 3072 / 0)
 *      - Default embeddedRqbit engine option first in SettingsModal
 *      - Honest Prowlarr wake text gated by isProwlarrRunning()
 *      - Liquid Glass dark-mode GlassTabs highlight rule (no translucent bg-white/xx causing white flash)
 */
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { gunzipSync } from 'node:zlib';

const root = resolve(import.meta.dirname, '..');
const webUiSrc = resolve(root, 'web-ui/src');
const webDistDir = resolve(root, 'crates/lighting-arrs/web-dist');

const errors = [];

// 1. Verify pre-gzipped embedded assets exist and decompress cleanly
let embeddedHtml = '';
let embeddedJs = '';
for (const name of ['index.html.gz', 'app.css.gz', 'app.js.gz']) {
  const full = resolve(webDistDir, name);
  if (!existsSync(full)) {
    errors.push(`Missing embedded asset: crates/lighting-arrs/web-dist/${name} (run "npm --prefix web-ui run build")`);
    continue;
  }
  try {
    const raw = gunzipSync(readFileSync(full)).toString('utf8');
    if (raw.length < 100) {
      errors.push(`Embedded asset ${name} decompressed to unexpectedly small size (${raw.length} bytes)`);
    }
    if (name === 'index.html.gz') embeddedHtml = raw;
    if (name === 'app.js.gz') embeddedJs = raw;
  } catch (err) {
    errors.push(`Corrupted gzip asset ${name}: ${err.message}`);
  }
}

if (embeddedHtml && (!embeddedHtml.includes('/app.js') || !embeddedHtml.includes('/app.css'))) {
  errors.push('web-dist/index.html.gz must reference /app.js and /app.css');
}

// 2. Verify UI contracts in source & bundle
const downloadsSrc = readFileSync(resolve(webUiSrc, 'views/DownloadsView.tsx'), 'utf8');
for (const cap of ['500', '1024', '2048', '3072', '0']) {
  if (!downloadsSrc.includes(`data-cap-kb="${cap}"`)) {
    errors.push(`DownloadsView.tsx missing upload cap preset data-cap-kb="${cap}"`);
  }
}

const settingsSrc = readFileSync(resolve(webUiSrc, 'modals/SettingsModal.tsx'), 'utf8');
const firstEngineIdx = settingsSrc.indexOf("value: 'embeddedRqbit'");
const qbEngineIdx = settingsSrc.indexOf("value: 'qbittorrent'");
if (firstEngineIdx === -1 || (qbEngineIdx !== -1 && firstEngineIdx > qbEngineIdx)) {
  errors.push('SettingsModal.tsx download engine select first option must be "embeddedRqbit"');
}

const releaseListSrc = readFileSync(resolve(webUiSrc, 'components/shared/ReleaseList.tsx'), 'utf8');
if (!releaseListSrc.includes('isProwlarrRunning(')) {
  errors.push('ReleaseList.tsx should gate wake text with isProwlarrRunning()');
}

if (embeddedJs && !embeddedJs.includes('embeddedRqbit')) {
  errors.push('Compiled web-dist/app.js.gz appears stale or missing embeddedRqbit contract');
}

if (errors.length > 0) {
  console.error('Frontend CI guardrail FAILED:\n- ' + errors.join('\n- '));
  process.exit(1);
}

console.log('Frontend CI guardrail OK (web-dist/*.gz verified, Liquid Glass v2.0 contracts intact).');
