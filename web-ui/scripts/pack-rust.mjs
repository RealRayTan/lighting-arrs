#!/usr/bin/env node
/**
 * Compresses Vite production output (index.html, app.css, app.js) into
 * crates/lighting-arrs/web-dist/*.gz for zero-overhead single-binary Rust embedding.
 */
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { gzipSync } from 'node:zlib';

const webUiRoot = resolve(import.meta.dirname, '..');
const distDir = resolve(webUiRoot, 'dist');
const outDir = resolve(webUiRoot, '../crates/lighting-arrs/web-dist');

mkdirSync(outDir, { recursive: true });

const files = ['index.html', 'app.css', 'app.js'];
let totalRaw = 0;
let totalGz = 0;

for (const name of files) {
  const raw = readFileSync(resolve(distDir, name));
  const gz = gzipSync(raw, { level: 9 });
  writeFileSync(resolve(outDir, `${name}.gz`), gz);
  totalRaw += raw.length;
  totalGz += gz.length;
  console.log(
    `  packed ${name.padEnd(10)} ${(raw.length / 1024).toFixed(1).padStart(6)} kB -> ${(gz.length / 1024).toFixed(1).padStart(6)} kB (.gz)`,
  );
}

console.log(
  `Total embedded web-dist: ${(totalRaw / 1024).toFixed(1)} kB raw -> ${(totalGz / 1024).toFixed(1)} kB gzipped`,
);
