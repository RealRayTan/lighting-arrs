#!/usr/bin/env node
/**
 * Deterministic zero-dependency local fixture server for LightingArrs WebUI testing.
 * Serves the exact embedded pre-gzipped bundle from crates/lighting-arrs/web-dist/*.gz
 * (or web-ui/dist with --dist) plus realistic local mock responses for every /api/* route.
 */
import { createServer } from 'node:http';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { gunzipSync } from 'node:zlib';

const repoRoot = resolve(import.meta.dirname, '..');
const webDistDir = resolve(repoRoot, 'crates/lighting-arrs/web-dist');
const viteDistDir = resolve(repoRoot, 'web-ui/dist');
const iconPath = resolve(repoRoot, 'crates/lighting-arrs/assets/icons/icon-256.png');
const homeFixturePath = resolve(repoRoot, 'design-lab/_home.json');
const refDir = resolve(repoRoot, 'design-lab/ref');

function loadRefImages() {
  const imgs = [];
  for (let i = 1; i <= 8; i += 1) {
    const p = resolve(refDir, `p${i}.jpg`);
    if (existsSync(p)) imgs.push(readFileSync(p));
  }
  return imgs;
}

function hashStr(s) {
  let h = 2166136261;
  for (let i = 0; i < s.length; i += 1) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

function escapeXml(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function makeLogoSvg(title) {
  const text = escapeXml(title || 'LIGHTING ARRS');
  const len = Math.max(4, text.length);
  const fontSize = len > 16 ? 34 : len > 10 ? 44 : 56;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="520" height="120" viewBox="0 0 520 120">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#ffffff" stop-opacity="0.98"/>
      <stop offset="100%" stop-color="#d8dee9" stop-opacity="0.90"/>
    </linearGradient>
    <filter id="s" x="-10%" y="-20%" width="120%" height="150%">
      <feDropShadow dx="0" dy="4" stdDeviation="6" flood-color="#000000" flood-opacity="0.65"/>
    </filter>
  </defs>
  <text x="4" y="84" fill="url(#g)" filter="url(#s)" font-family="-apple-system, BlinkMacSystemFont, 'SF Pro Display', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei UI', sans-serif" font-size="${fontSize}" font-weight="800" letter-spacing="-0.02em">${text}</text>
</svg>`;
}

function makeFallbackBackdropSvg(seed, isPortrait) {
  const w = isPortrait ? 342 : 1280;
  const h = isPortrait ? 513 : 720;
  const palettes = [
    ['#1d2b44', '#b66a2e', '#f2c17d'],
    ['#0c2233', '#1c5d78', '#52b2cf'],
    ['#2a1829', '#7a3048', '#d98a5b'],
    ['#16261f', '#346652', '#95c9a7'],
  ];
  const [c1, c2, c3] = palettes[seed % palettes.length];
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="${c1}"/>
      <stop offset="55%" stop-color="${c2}"/>
      <stop offset="100%" stop-color="${c3}"/>
    </linearGradient>
  </defs>
  <rect width="${w}" height="${h}" fill="url(#bg)"/>
  <circle cx="${Math.round(w * 0.65)}" cy="${Math.round(h * 0.32)}" r="${Math.round(Math.min(w, h) * 0.28)}" fill="#ffffff" fill-opacity="0.16"/>
</svg>`;
}

function buildFallbackHome() {
  const cards = [
    {
      id: 1003596,
      kind: 'movie',
      title: '复仇者联盟5',
      originalTitle: 'Avengers: Doomsday',
      year: '2026',
      rating: 7.6,
      overview: '来自三个截然不同宇宙的英雄被命运推向生死对决，共同面对前所未见的终极危机。',
      posterPath: '/poster-avengers.jpg',
      backdropPath: '/backdrop-avengers.jpg',
      logoPath: '/logo-avengers.png',
    },
    {
      id: 693134,
      kind: 'movie',
      title: '沙丘2',
      originalTitle: 'Dune: Part Two',
      year: '2024',
      rating: 8.3,
      overview: '保罗·厄崔迪与弗雷曼人联手，在浩瀚沙海之上开启复仇与预言交织的史诗征程。',
      posterPath: '/poster-dune.jpg',
      backdropPath: '/backdrop-dune.jpg',
      logoPath: '/logo-dune.png',
    },
    {
      id: 95396,
      kind: 'tv',
      title: '人生切割术',
      originalTitle: 'Severance',
      year: '2022',
      rating: 8.4,
      overview: '卢蒙工业员工接受记忆分离手术，工作与生活的人格彼此隔绝，却在层层谜团中逐步觉醒。',
      posterPath: '/poster-severance.jpg',
      backdropPath: '/backdrop-severance.jpg',
      logoPath: '/logo-severance.png',
    },
    {
      id: 335984,
      kind: 'movie',
      title: '银翼杀手 2049',
      originalTitle: 'Blade Runner 2049',
      year: '2017',
      rating: 7.6,
      overview: '新一代银翼杀手 K 揭开尘封三十年的秘密，踏上寻找前代银翼杀手戴克的雨夜之旅。',
      posterPath: '/poster-br2049.jpg',
      backdropPath: '/backdrop-br2049.jpg',
      logoPath: '/logo-br2049.png',
    },
  ];
  return {
    configured: true,
    hero: cards,
    featuredLandscape: cards,
    trending: cards,
    movies: cards.filter((c) => c.kind === 'movie'),
    tv: cards.filter((c) => c.kind === 'tv'),
    topRated: cards,
  };
}

function loadHomeFixture() {
  if (existsSync(homeFixturePath)) {
    try {
      return JSON.parse(readFileSync(homeFixturePath, 'utf8'));
    } catch {
      // fall through
    }
  }
  return buildFallbackHome();
}

function buildLogoLookup(home) {
  const map = new Map();
  const pools = [
    home.hero,
    home.featuredLandscape,
    home.trending,
    home.movies,
    home.tv,
    home.topRated,
  ];
  for (const arr of pools) {
    if (!Array.isArray(arr)) continue;
    for (const c of arr) {
      if (c?.logoPath) {
        const clean = c.logoPath.replace(/^\/+/, '');
        if (!map.has(clean)) map.set(clean, c.title || c.originalTitle || 'LightingArrs');
      }
    }
  }
  return map;
}

function makeReleases(query) {
  const clean = (query || 'Avengers Doomsday 2026').trim();
  return [
    {
      guid: 'rel-1',
      title: `${clean}.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.7.1.Atmos-Framestor`,
      indexer: '1337x + RuTracker',
      sizeBytes: 64.8 * 1024 ** 3,
      seeders: 184,
      infoHash: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678',
      magnetUrl: 'magnet:?xt=urn:btih:a1b2c3d4e5f60718293a4b5c6d7e8f9012345678',
      hasMagnet: true,
      hasTorrent: true,
      isTv: /S\d\d|Complete/i.test(clean),
      badges: {
        resolution: '4K',
        remux: true,
        dolbyVision: true,
        hdr: true,
        truehd: true,
        atmos: true,
        multiIndexerCount: 2,
      },
      probe: {
        speedTier: 'blazing',
        speedLabel: '国内 IPv6 极速 · 12 节点',
        liveSeeders: 216,
        liveLeechers: 48,
        liveCompleted: 1200,
        trackersResponded: 4,
        peerProbed: true,
        sampledPeers: 32,
        ipv6Peers: 18,
        cnIpv6Peers: 12,
        cmccIpv6Peers: 5,
      },
    },
    {
      guid: 'rel-2',
      title: `${clean}.2160p.WEB-DL.DDP5.1.Atmos.DV.H.265-FLUX`,
      indexer: 'TorrentGalaxy',
      sizeBytes: 22.4 * 1024 ** 3,
      seeders: 96,
      infoHash: 'b2c3d4e5f60718293a4b5c6d7e8f901234567890',
      magnetUrl: 'magnet:?xt=urn:btih:b2c3d4e5f60718293a4b5c6d7e8f901234567890',
      hasMagnet: true,
      isTv: /S\d\d|Complete/i.test(clean),
      badges: {
        resolution: '4K',
        dolbyVision: true,
        ddp: true,
        atmos: true,
      },
      probe: {
        speedTier: 'fast',
        speedLabel: '实时高活跃',
        liveSeeders: 94,
        liveLeechers: 19,
        liveCompleted: 540,
        trackersResponded: 3,
        peerProbed: false,
      },
    },
    {
      guid: 'rel-3',
      title: `${clean}.1080p.BluRay.DTS-HD.MA.5.1.x264-DON`,
      indexer: 'RuTracker',
      sizeBytes: 14.2 * 1024 ** 3,
      seeders: 14,
      infoHash: 'c3d4e5f60718293a4b5c6d7e8f901234567890ab',
      downloadUrl: 'http://127.0.0.1/mock.torrent',
      hasTorrent: true,
      isTv: /S\d\d|Complete/i.test(clean),
      badges: {
        resolution: '1080P',
        pureDts: true,
      },
      probe: {
        speedTier: 'slow',
        speedLabel: '低活跃',
        liveSeeders: 11,
        liveLeechers: 3,
        liveCompleted: 82,
        trackersResponded: 2,
        peerProbed: false,
      },
    },
  ];
}

export function startFixtureServer({ port = 0, useDist = false } = {}) {
  const home = loadHomeFixture();
  const logoLookup = buildLogoLookup(home);
  const refImages = loadRefImages();
  const iconBuf = existsSync(iconPath) ? readFileSync(iconPath) : null;

  const state = {
    mode: 'idle', // 'idle' | 'active'
    uploadLimitKB: 2048,
    idleSleepMins: 15,
    autostartEnabled: true,
    downloadEngine: 'embeddedRqbit',
    boundNic: 'WLAN',
    moviesDir: 'D:\\电影',
    tvDir: 'D:\\电视剧',
    installDir: 'D:\\LightingArrs',
  };

  function readStaticAsset(name) {
    if (useDist) {
      const p = resolve(viteDistDir, name);
      if (existsSync(p)) return readFileSync(p);
    }
    const gz = resolve(webDistDir, `${name}.gz`);
    if (existsSync(gz)) return gunzipSync(readFileSync(gz));
    const fallback = resolve(viteDistDir, name);
    if (existsSync(fallback)) return readFileSync(fallback);
    return null;
  }

  function buildDisk() {
    const vol = {
      root: 'D:\\',
      label: '电影库·剧集库',
      path: 'D:\\电影',
      freeBytes: 201.56 * 1024 ** 3,
      totalBytes: 1863 * 1024 ** 3,
      usedPercent: 89,
      lowSpace: false,
      criticalSpace: false,
    };
    return { movies: vol, tv: vol, volumes: [vol] };
  }

  function buildStatus() {
    const active = state.mode === 'active';
    return {
      installDir: state.installDir,
      hasTmdbKey: true,
      hasJellyfinKey: true,
      prowlarrInstalled: true,
      qbInstalled: true,
      qbIniReady: true,
      qbBoundNic: state.boundNic,
      downloadEngine: state.downloadEngine,
      uploadLimitKB: state.uploadLimitKB,
      uploadLimitKb: state.uploadLimitKB,
      idleSleepMins: state.idleSleepMins,
      autostartEnabled: state.autostartEnabled,
      moviesDir: state.moviesDir,
      tvDir: state.tvDir,
      mediaServerName: 'Jellyfin',
      mediaServerOnline: true,
      mediaServerUrl: 'http://127.0.0.1:8096',
      warnings: [],
      disk: buildDisk(),
      services: [
        {
          id: 'qbittorrent',
          name: '内置 BT 引擎',
          port: 0,
          pid: null,
          webuiUrl: 'http://127.0.0.1:8080',
          state: { kind: active ? 'running' : 'sleeping' },
        },
        {
          id: 'prowlarr',
          name: 'Prowlarr',
          port: 9696,
          pid: active ? 18420 : null,
          webuiUrl: 'http://127.0.0.1:9696',
          state: { kind: active ? 'running' : 'sleeping' },
        },
      ],
    };
  }

  function buildDownloadsSnapshot() {
    const disk = buildDisk();
    if (state.mode !== 'active') {
      return {
        online: false,
        downBps: 0,
        upBps: 0,
        activeNic: state.boundNic,
        encryptionMode: 'Prefer',
        dhtNodes: 0,
        trackerCount: 0,
        uploadLimitKB: state.uploadLimitKB,
        uploadLimitKb: state.uploadLimitKB,
        peerBreakdown: { live: 0, liveTcp: 0, liveUtp: 0 },
        health: {
          level: 'idle',
          headline: '深度休眠 (0 MB) · WLAN · MSE/PE 就绪',
          checks: [
            { title: '内置 BT 引擎', detail: '当前处于深度休眠状态，点击下载时 1 秒内冷启。', level: 'ok', actionLabel: '手动启动', actionKind: 'wake' },
            { title: '物理网卡绑定', detail: `已绑定 ${state.boundNic}，绕过 Mihomo TUN 虚拟网卡。`, level: 'ok', actionLabel: '查看网卡', actionKind: 'engines' },
            { title: '磁盘余量', detail: 'D:\\ 剩余 201.56 GB，可容纳 4K Remux 影片。', level: 'ok', actionLabel: '目录设置', actionKind: 'settings' },
          ],
        },
        disk,
        tasks: [],
      };
    }

    return {
      online: true,
      downBps: 42.6 * 1024 * 1024,
      upBps: 1.45 * 1024 * 1024,
      activeNic: state.boundNic,
      encryptionMode: 'Prefer',
      dhtNodes: 268,
      trackerCount: 14,
      uploadLimitKB: state.uploadLimitKB,
      uploadLimitKb: state.uploadLimitKB,
      peerBreakdown: { live: 34, liveTcp: 26, liveUtp: 8, liveSeeders: 29, connecting: 4, seen: 92, queued: 12 },
      health: {
        level: 'ok',
        headline: '运行中 · WLAN 直连 · 34 活跃节点',
        checks: [
          { title: '物理网卡直连', detail: `流量稳定走 ${state.boundNic}（IPv4 + IPv6 双栈）。`, level: 'ok' },
          { title: 'MSE/PE 加密', detail: '协议加密已启用，DoH 直连 Tracker 正常响应。', level: 'ok' },
          { title: '上传限速保护', detail: `当前全局上行上限 ${state.uploadLimitKB} KB/s，完成后自动停种。`, level: 'ok' },
        ],
      },
      disk,
      tasks: [
        {
          hash: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678',
          name: 'Avengers.Doomsday.2026.2160p.UHD.BluRay.REMUX.DV.TrueHD.Atmos-Framestor',
          progress: 0.642,
          sizeBytes: 64.8 * 1024 ** 3,
          dlspeedBps: 31.4 * 1024 * 1024,
          upspeedBps: 1.02 * 1024 * 1024,
          etaSecs: 742,
          seeds: 24,
          paused: false,
          state: 'downloading',
          category: 'movies',
        },
        {
          hash: 'b2c3d4e5f60718293a4b5c6d7e8f901234567890',
          name: 'Severance.S02.2160p.ATVP.WEB-DL.DDP5.1.Atmos.DV.H.265-FLUX',
          progress: 0.285,
          sizeBytes: 38.2 * 1024 ** 3,
          dlspeedBps: 11.2 * 1024 * 1024,
          upspeedBps: 430 * 1024,
          etaSecs: 2480,
          seeds: 10,
          paused: false,
          state: 'downloading',
          category: 'tv',
        },
      ],
    };
  }

  function buildTorrentDetail() {
    return {
      peerBreakdown: { live: 24, connecting: 3, seen: 68, queued: 8 },
      peers: [
        { addr: '[2409:8a55:1c20::42]:51413', client: 'qBittorrent 5.0', connKind: 'TCP · IPv6', state: 'live', incoming: false, downloadedBytes: 12.4 * 1024 ** 3, uploadedBytes: 210 * 1024 ** 2 },
        { addr: '112.90.148.23:49812', client: 'Transmission 4.0', connKind: 'uTP · IPv4', state: 'live', incoming: true, downloadedBytes: 8.1 * 1024 ** 3, uploadedBytes: 98 * 1024 ** 2 },
        { addr: '[2408:8207:45b::19]:6881', client: 'librqbit 8.1', connKind: 'TCP · IPv6', state: 'connecting', incoming: false, downloadedBytes: 0, uploadedBytes: 0 },
      ],
      trackers: [
        'udp://tracker.opentrackr.org:1337/announce',
        'udp://open.stealth.si:80/announce',
        'udp://tracker.torrent.eu.org:451/announce',
        'https://tracker.tamersunion.org:443/announce',
      ],
      files: [
        { id: 0, path: 'Avengers.Doomsday.2026.2160p.REMUX.mkv', sizeBytes: 64.6 * 1024 ** 3, progressBytes: 41.5 * 1024 ** 3, included: true },
        { id: 1, path: 'Subtitles/zh-Hans.ass', sizeBytes: 210 * 1024, progressBytes: 210 * 1024, included: true },
        { id: 2, path: 'Extras/Behind.The.Scenes.mkv', sizeBytes: 205 * 1024 ** 2, progressBytes: 0, included: false },
      ],
      piecesHave: 2140,
      piecesTotal: 3328,
      pieceBuckets: Array.from({ length: 72 }, (_, i) => (i < 42 ? 2 : i < 50 ? 1 : 0)),
    };
  }

  function buildTitleDetail(kind, id) {
    const all = [
      ...(home.hero || []),
      ...(home.featuredLandscape || []),
      ...(home.movies || []),
      ...(home.tv || []),
      ...(home.topRated || []),
    ];
    const hit = all.find((c) => Number(c.id) === Number(id)) || home.hero?.[0] || buildFallbackHome().hero[0];
    return {
      ...hit,
      kind: kind || hit.kind || 'movie',
      runtime: (kind || hit.kind) === 'tv' ? 52 : 165,
      genres: ['科幻', '动作', '冒险'],
      trailerKey: null,
      director: { id: 101, name: '乔·罗素', profilePath: '/cast-director.jpg' },
      cast: [
        { id: 201, name: '小罗伯特·唐尼', character: 'Victor von Doom', profilePath: '/cast-1.jpg' },
        { id: 202, name: '克里斯·埃文斯', character: 'Steve Rogers', profilePath: '/cast-2.jpg' },
        { id: 203, name: '克里斯·海姆斯沃斯', character: 'Thor', profilePath: '/cast-3.jpg' },
        { id: 204, name: '佩德罗·帕斯卡', character: 'Reed Richards', profilePath: '/cast-4.jpg' },
      ],
      seasons: (kind || hit.kind) === 'tv'
        ? [
            { seasonNumber: 1, name: '第 1 季', episodeCount: 9 },
            { seasonNumber: 2, name: '第 2 季', episodeCount: 10 },
          ]
        : [],
    };
  }

  const server = createServer(async (req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1');
    const path = url.pathname;

    const sendJson = (obj, code = 200) => {
      res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' });
      res.end(JSON.stringify(obj));
    };

    const readBody = async () => {
      const chunks = [];
      for await (const c of req) chunks.push(c);
      try {
        return JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}');
      } catch {
        return {};
      }
    };

    // Fixture control endpoint
    if (path === '/__fixture/state' && req.method === 'POST') {
      const body = await readBody();
      if (body.mode === 'idle' || body.mode === 'active') state.mode = body.mode;
      if (typeof body.uploadLimitKB === 'number') state.uploadLimitKB = body.uploadLimitKB;
      return sendJson({ ok: true, state });
    }

    // Static assets
    if (path === '/' || path === '/index.html') {
      const buf = readStaticAsset('index.html');
      if (!buf) { res.writeHead(404); return res.end('index.html not built'); }
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      return res.end(buf);
    }
    if (path === '/app.css') {
      const buf = readStaticAsset('app.css');
      if (!buf) { res.writeHead(404); return res.end('app.css not built'); }
      res.writeHead(200, { 'Content-Type': 'text/css; charset=utf-8' });
      return res.end(buf);
    }
    if (path === '/app.js') {
      const buf = readStaticAsset('app.js');
      if (!buf) { res.writeHead(404); return res.end('app.js not built'); }
      res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
      return res.end(buf);
    }
    if (path === '/icon.png') {
      if (iconBuf) {
        res.writeHead(200, { 'Content-Type': 'image/png', 'Cache-Control': 'public, max-age=3600' });
        return res.end(iconBuf);
      }
      res.writeHead(204);
      return res.end();
    }

    // Same-origin TMDB image fixture proxy
    if (path.startsWith('/api/tmdb/img/')) {
      const parts = path.replace('/api/tmdb/img/', '').split('/');
      const size = parts[0] || 'w780';
      const file = parts.slice(1).join('/');
      if (file.endsWith('.png')) {
        const title = logoLookup.get(file) || 'LightingArrs';
        res.writeHead(200, { 'Content-Type': 'image/svg+xml; charset=utf-8', 'Cache-Control': 'public, max-age=3600' });
        return res.end(makeLogoSvg(title));
      }
      if (refImages.length > 0) {
        const buf = refImages[hashStr(file) % refImages.length];
        res.writeHead(200, { 'Content-Type': 'image/jpeg', 'Cache-Control': 'public, max-age=3600' });
        return res.end(buf);
      }
      res.writeHead(200, { 'Content-Type': 'image/svg+xml; charset=utf-8' });
      return res.end(makeFallbackBackdropSvg(hashStr(file), size === 'w342' || size === 'w185'));
    }

    // API routes
    if (path === '/api/tmdb/home') return sendJson(home);
    if (path.startsWith('/api/tmdb/brand/')) return sendJson(home.featuredLandscape || home.hero || []);
    if (path === '/api/tmdb/search') {
      const q = (url.searchParams.get('q') || '').toLowerCase();
      const pool = [...(home.hero || []), ...(home.movies || []), ...(home.tv || [])];
      const uniq = new Map();
      for (const c of pool) uniq.set(`${c.kind}:${c.id}`, c);
      const list = Array.from(uniq.values()).filter(
        (c) => !q || `${c.title} ${c.originalTitle}`.toLowerCase().includes(q),
      );
      return sendJson((list.length ? list : Array.from(uniq.values())).slice(0, 6));
    }
    if (path.startsWith('/api/tmdb/title/')) {
      const [, , , , kind, id] = path.split('/');
      return sendJson(buildTitleDetail(kind, id));
    }
    if (path.startsWith('/api/tmdb/person/')) {
      return sendJson({
        id: 201,
        name: '小罗伯特·唐尼',
        department: 'Acting',
        biography: '美国演员、制片人，代表作涵盖漫威电影宇宙与《奥本海默》。',
        birthday: '1965-04-04',
        placeOfBirth: 'New York City, USA',
        profilePath: '/cast-1.jpg',
        knownFor: (home.movies || home.hero || []).slice(0, 4),
      });
    }
    if (path === '/api/status') return sendJson(buildStatus());
    if (path === '/api/qb/snapshot') return sendJson(buildDownloadsSnapshot());
    if (path.startsWith('/api/qb/torrent/') && path.endsWith('/details')) return sendJson(buildTorrentDetail());
    if (path === '/api/network/adapters') {
      return sendJson({
        boundInterface: state.boundNic,
        recommendedInterface: 'WLAN',
        proxyTunDetected: true,
        adapters: [
          { id: 'wlan0', friendlyName: 'WLAN', description: 'RZ616 Wi-Fi 6E 160MHz', linkSpeedMbps: 2402, isVirtual: false, recommended: true },
          { id: 'mihomo', friendlyName: 'Mihomo', description: 'Meta Tunnel', linkSpeedMbps: 100000, isVirtual: true, recommended: false },
          { id: 'loopback', friendlyName: 'Loopback Pseudo-Interface 1', description: 'Software Loopback Interface 1', linkSpeedMbps: 1073, isVirtual: true, recommended: false },
        ],
      });
    }
    if (path === '/api/bootstrap/status') return sendJson({ phase: 'idle', percent: 100 });
    if (path === '/api/search') return sendJson(makeReleases(url.searchParams.get('q') || ''));
    if (path === '/api/search/probe' && req.method === 'POST') return sendJson({ results: {} });

    if (path.startsWith('/api/logs/') && path.endsWith('/stream')) {
      res.writeHead(200, {
        'Content-Type': 'text/event-stream',
        'Cache-Control': 'no-cache',
        Connection: 'keep-alive',
      });
      if (state.mode === 'active') {
        res.write(`data: ${JSON.stringify({ stream: 'INFO', line: 'Embedded librqbit listening on WLAN (MSE/PE Prefer, DHT 268 nodes)' })}\n\n`);
      }
      const keep = setInterval(() => res.write(': ping\n\n'), 15000);
      req.on('close', () => clearInterval(keep));
      return;
    }
    if (path.startsWith('/api/logs/') && path.endsWith('/clear') && req.method === 'POST') {
      return sendJson({ ok: true });
    }
    if (path.startsWith('/api/logs/')) {
      return sendJson(
        state.mode === 'active'
          ? [{ stream: 'INFO', line: 'Embedded librqbit ready on WLAN' }]
          : [],
      );
    }

    if (path === '/api/settings' && req.method === 'POST') {
      const body = await readBody();
      if (typeof body.uploadLimitKB === 'number') state.uploadLimitKB = body.uploadLimitKB;
      if (typeof body.idleSleepMins === 'number') state.idleSleepMins = body.idleSleepMins;
      if (body.downloadEngine) state.downloadEngine = body.downloadEngine;
      if (body.moviesDir) state.moviesDir = body.moviesDir;
      if (body.tvDir) state.tvDir = body.tvDir;
      return sendJson({ ok: true });
    }
    if (path === '/api/autostart' && req.method === 'POST') {
      const body = await readBody();
      state.autostartEnabled = Boolean(body.enabled);
      return sendJson({ ok: true });
    }
    if (path === '/api/network/bind-qb' && req.method === 'POST') {
      const body = await readBody();
      state.boundNic = body.interface || 'WLAN';
      return sendJson({ message: `已绑定物理网卡 ${state.boundNic}` });
    }
    if (path.startsWith('/api/services/') && req.method === 'POST') {
      if (path.endsWith('/stop') || path.endsWith('/sleep')) state.mode = 'idle';
      else if (path.endsWith('/start') || path.endsWith('/wake')) state.mode = 'active';
      return sendJson({ ok: true });
    }
    if (path.startsWith('/api/qb/') && req.method === 'POST') {
      return sendJson({ ok: true, message: '操作已完成' });
    }

    sendJson({ error: `Unhandled fixture route: ${path}` }, 404);
  });

  return new Promise((resolvePromise, reject) => {
    server.on('error', reject);
    server.listen(port, '127.0.0.1', () => {
      const addr = server.address();
      resolvePromise({
        url: `http://127.0.0.1:${addr.port}`,
        port: addr.port,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}

// Standalone CLI mode
if (import.meta.url === `file://${process.argv[1]?.replace(/\\/g, '/')}` || process.argv[1]?.endsWith('ui-fixture-server.mjs')) {
  const portArgIdx = process.argv.indexOf('--port');
  const port = portArgIdx !== -1 ? Number(process.argv[portArgIdx + 1]) || 7861 : 7861;
  const useDist = process.argv.includes('--dist');
  const srv = await startFixtureServer({ port, useDist });
  console.log(`LightingArrs UI fixture server listening at ${srv.url} (${useDist ? 'web-ui/dist' : 'web-dist/*.gz'})`);
}
