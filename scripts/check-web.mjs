#!/usr/bin/env node
/**
 * Lightweight zero-dependency frontend CI guardrail for LightingArrs.
 * Catches:
 *   1. JavaScript syntax errors (`node --check`)
 *   2. Stale/removed identifier references (e.g. `goodItems` ReferenceError)
 *   3. Missing DOM `#id` selectors referenced by `app.js`
 *   4. Critical UI contract regressions (default embeddedRqbit option, 2M/3M upload caps, honest Prowlarr wake text)
 */
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const webDir = resolve(root, 'crates/lighting-arrs/web');
const appJsPath = resolve(webDir, 'app.js');
const indexHtmlPath = resolve(webDir, 'index.html');

const appJs = readFileSync(appJsPath, 'utf8');
const indexHtml = readFileSync(indexHtmlPath, 'utf8');

const errors = [];

// 1. JS syntax check via Node's own parser
try {
  execFileSync(process.execPath, ['--check', appJsPath], { stdio: 'pipe' });
} catch (err) {
  errors.push(`Syntax error in app.js:\n${err.stderr?.toString() || err.message}`);
}

// 2. Guard against removed legacy symbols that previously caused runtime ReferenceErrors
const bannedSymbols = [
  'goodItems',
  'dtsItems',
  'sortReleasesWithLiveProbe',
  'probeSearchReleases',
];
for (const sym of bannedSymbols) {
  const re = new RegExp(`\\b${sym}\\b`);
  if (re.test(appJs)) {
    errors.push(`Found removed legacy symbol "${sym}" in app.js`);
  }
}

// 3. Verify every static $('#id') selector in app.js resolves to an id in index.html or app.js templates
const definedIds = new Set();
for (const src of [indexHtml, appJs]) {
  for (const m of src.matchAll(/\bid="([a-zA-Z0-9_-]+)"/g)) {
    definedIds.add(m[1]);
  }
}
const missingIds = new Set();
for (const m of appJs.matchAll(/\$\(\s*['"]#([a-zA-Z0-9_-]+)['"]/g)) {
  const id = m[1];
  if (!definedIds.has(id)) {
    missingIds.add(id);
  }
}
if (missingIds.size > 0) {
  errors.push(`Unmatched DOM #id selectors in app.js: ${[...missingIds].join(', ')}`);
}

// 4. Critical UI contract checks
for (const cap of ['500', '1024', '2048', '3072', '0']) {
  if (!indexHtml.includes(`data-cap-kb="${cap}"`)) {
    errors.push(`index.html missing upload cap preset data-cap-kb="${cap}"`);
  }
}

const engineSelectMatch = indexHtml.match(/<select id="set-download-engine"[\s\S]*?<\/select>/);
if (!engineSelectMatch) {
  errors.push('index.html missing #set-download-engine select');
} else {
  const firstOpt = engineSelectMatch[0].match(/<option value="([^"]+)"/);
  if (!firstOpt || firstOpt[1] !== 'embeddedRqbit') {
    errors.push(`#set-download-engine first option should be "embeddedRqbit", got "${firstOpt?.[1]}"`);
  }
}

if (!appJs.includes('isProwlarrRunning()')) {
  errors.push('app.js should gate wake text with isProwlarrRunning()');
}

if (errors.length > 0) {
  console.error('Frontend CI guardrail FAILED:\n- ' + errors.join('\n- '));
  process.exit(1);
}

console.log(`Frontend CI guardrail OK (checked ${definedIds.size} DOM IDs, syntax valid, contracts intact).`);
