/* LightingArrs v1.1 — Apple TV Liquid Glass & Fluid Motion Cinema Controller */
(() => {
  'use strict';

  const TMDB_IMG = 'https://image.tmdb.org/t/p';
  const REDUCED_MOTION = window.matchMedia('(prefers-reduced-motion: reduce)');

  const VIEW_META = {
    discover: {
      label: '影院',
      icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-6h-6v6H4a1 1 0 0 1-1-1v-9.5Z"/></svg>',
    },
    search: {
      label: '蓝光直搜',
      icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="3"/></svg>',
    },
    downloads: {
      label: '下载队列',
      icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 3v12m0 0-4-4m4 4 4-4M4 19h16"/></svg>',
    },
    engines: {
      label: '引擎休眠',
      icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M13 2 3 14h9l-1 8 10-12h-9l1-8Z"/></svg>',
    },
  };

  const BRAND_LABELS = {
    apple: 'Apple TV+ 精选',
    hbo: 'HBO 殿堂剧集',
    a24: 'A24 独立影业',
    disney: 'Disney & Pixar 精选',
    netflix: 'Netflix 原创高分',
    scifi: '高分科幻 4K 原盘',
  };

  const state = {
    view: 'discover',
    status: null,
    home: null,
    cardIndex: new Map(),
    heroIdx: 0,
    heroLayer: 'a',
    heroPaused: false,
    heroSeq: 0,
    heroTimer: null,
    artSeed: Math.floor(Math.random() * 100),
    directCat: 'all',
    directResults: [],
    directFilters: {
      magnetOnly: false,
      only4k: false,
      hideDts: false,
      indexer: '',
    },
    detailResults: [],
    detailTargetCat: 'movies',
    detailFilters: {
      magnetOnly: false,
      hideDts: false,
    },
    grabbedGuids: new Set(),
    activeLogService: 'prowlarr',
    logSource: null,
    logLines: [],
    dlTimer: null,
    bootstrapTimer: null,
    sidebarCloseTimer: null,
    sidebarPinned: false,
    spotlightTimer: null,
    spotlightIdx: -1,
    lastSearchQuery: '',
  };

  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

  function esc(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function fmtBytes(n) {
    if (!n || n <= 0) return '0 B';
    const u = ['B', 'KB', 'MB', 'GB', 'TB'];
    let v = n, i = 0;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
    return `${v.toFixed(i >= 3 ? 2 : i >= 2 ? 1 : 0)} ${u[i]}`;
  }
  function fmtSpeed(bps) { return bps > 0 ? `${fmtBytes(bps)}/s` : '0 B/s'; }
  function fmtEta(sec) {
    if (!sec || sec <= 0 || sec >= 8640000) return '—';
    const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
    return h > 0 ? `${h}h ${String(m).padStart(2, '0')}m` : m > 0 ? `${m}m ${String(s).padStart(2, '0')}s` : `${s}s`;
  }

  function mediaDirFor(isTv) {
    const dir = isTv ? state.status?.tvDir : state.status?.moviesDir;
    return (dir && dir.trim()) ? dir.trim() : '默认下载目录';
  }

  function toast(msg, kind = 'ok') {
    const rack = $('#toast-rack');
    const el = document.createElement('div');
    el.className = `toast ${kind}`;
    el.textContent = msg;
    rack.appendChild(el);
    setTimeout(() => {
      el.classList.add('is-leaving');
      setTimeout(() => el.remove(), 280);
    }, 3200);
  }

  async function api(url, opts = {}) {
    const res = await fetch(url, {
      headers: { 'Content-Type': 'application/json', ...(opts.headers || {}) },
      ...opts,
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    return data;
  }

  function runViewTransition(domMutator, onFinished) {
    if (document.startViewTransition && !REDUCED_MOTION.matches) {
      const vt = document.startViewTransition(domMutator);
      if (onFinished) vt.finished.finally(onFinished);
      return vt;
    }
    domMutator();
    if (onFinished) onFinished();
    return null;
  }

  // ---------- L2 Liquid Sliding Active Pill Helper ----------
  function syncSlidingPill(container, activeEl) {
    if (!container) return;
    const pill = $('.sliding-pill', container);
    if (!pill) return;
    if (!activeEl) {
      pill.classList.remove('is-ready');
      container.classList.remove('pill-active');
      return;
    }
    const cRect = container.getBoundingClientRect();
    const aRect = activeEl.getBoundingClientRect();
    if (aRect.width === 0 || aRect.height === 0) return;

    const x = aRect.left - cRect.left + container.scrollLeft;
    const y = aRect.top - cRect.top + container.scrollTop;
    pill.style.width = `${aRect.width}px`;
    pill.style.height = `${aRect.height}px`;
    pill.style.transform = `translate3d(${x}px, ${y}px, 0)`;
    container.classList.add('pill-active');
    requestAnimationFrame(() => pill.classList.add('is-ready'));
  }

  function syncSidebarPill() {
    const track = $('#sidebar-track');
    const active = $('.side-item.active', track);
    syncSlidingPill(track, active);
  }

  // ---------- L3 Blur-Up Image Decode Reveal ----------
  function preloadImage(url) {
    return new Promise((resolve) => {
      if (!url) { resolve(false); return; }
      const img = new Image();
      img.decoding = 'async';
      img.src = url;
      if (img.decode) {
        img.decode().then(() => resolve(true)).catch(() => resolve(true));
      } else {
        img.onload = () => resolve(true);
        img.onerror = () => resolve(false);
      }
    });
  }

  function wireRevealImages(root) {
    $$('img.reveal-img', root).forEach((img) => {
      const mark = () => img.classList.add('is-loaded');
      if (img.complete && img.naturalWidth > 0) {
        mark();
      } else {
        img.addEventListener('load', mark, { once: true });
        img.addEventListener('error', mark, { once: true });
      }
    });
  }

  // ---------- Collapsible Floating Liquid Glass Sidebar ----------
  function openSidebar(pinned = false) {
    clearTimeout(state.sidebarCloseTimer);
    state.sidebarPinned = pinned || state.sidebarPinned;
    document.body.classList.add('sidebar-open');
    document.body.classList.toggle('sidebar-pinned', state.sidebarPinned);
    $('#nav-trigger').setAttribute('aria-expanded', 'true');
    requestAnimationFrame(syncSidebarPill);
  }

  function closeSidebar(immediate = false) {
    clearTimeout(state.sidebarCloseTimer);
    const run = () => {
      state.sidebarPinned = false;
      document.body.classList.remove('sidebar-open', 'sidebar-pinned');
      $('#nav-trigger').setAttribute('aria-expanded', 'false');
    };
    if (immediate) run();
    else state.sidebarCloseTimer = setTimeout(run, 260);
  }

  function syncNavTrigger(view) {
    const m = VIEW_META[view] || VIEW_META.discover;
    $('#nav-trigger-icon').innerHTML = m.icon;
    $('#nav-trigger-label').textContent = m.label;
  }

  // ---------- Native Top-Layer Dialog Helpers ----------
  let supportsDisplayTransition;
  function canTransitionDisplay() {
    if (supportsDisplayTransition !== undefined) return supportsDisplayTransition;
    if (!window.CSS?.supports?.('transition-behavior', 'allow-discrete') || !document.body) return false;
    const probe = document.createElement('div');
    probe.style.cssText = 'transition: display 1s allow-discrete !important; display: block;';
    document.body.appendChild(probe);
    getComputedStyle(probe).display;
    probe.style.display = 'none';
    supportsDisplayTransition = getComputedStyle(probe).display === 'block';
    probe.remove();
    return supportsDisplayTransition;
  }
  function supportsTopLayerExit() {
    return window.CSS?.supports?.('overlay', 'auto') && canTransitionDisplay();
  }

  async function closeDialog(dialog) {
    if (!dialog.open) return;
    if (!supportsTopLayerExit()) {
      dialog.setAttribute('data-closing', '');
      const anims = dialog.getAnimations({ subtree: true });
      if (anims.length > 0) {
        await Promise.race([
          Promise.allSettled(anims.map((a) => a.finished)),
          new Promise((r) => setTimeout(r, 400)),
        ]);
      }
      if (!dialog.hasAttribute('data-closing')) return;
      dialog.removeAttribute('data-closing');
    }
    dialog.close();
    $$('.tv-card.vt-active').forEach((el) => el.classList.remove('vt-active'));
  }

  function wireDialog(dialog) {
    dialog.addEventListener('cancel', (ev) => {
      ev.preventDefault();
      closeDialog(dialog);
    });
    if (!('closedBy' in HTMLDialogElement.prototype)) {
      dialog.addEventListener('click', (ev) => {
        if (ev.target !== dialog) return;
        const r = dialog.getBoundingClientRect();
        const inside = r.top <= ev.clientY && ev.clientY <= r.top + r.height
          && r.left <= ev.clientX && ev.clientX <= r.left + r.width;
        if (!inside) closeDialog(dialog);
      });
    }
  }

  // ---------- View Navigation ----------
  function switchView(nextView) {
    closeSidebar(true);
    syncNavTrigger(nextView);
    if (state.view === nextView) return;

    const updateDom = () => {
      state.view = nextView;
      $$('.side-item[data-view]').forEach((b) => b.classList.toggle('active', b.dataset.view === nextView));
      $$('.side-brand').forEach((b) => b.classList.remove('active'));
      $$('.view').forEach((sec) => {
        const match = sec.id === `view-${nextView}`;
        sec.hidden = !match;
        sec.classList.toggle('active', match);
      });
    };

    const after = () => {
      $(`#${nextView}-heading`)?.focus({ preventScroll: true });
      syncSidebarPill();
      if (nextView === 'search') {
        syncSlidingPill($('#search-cat-group'), $('#search-cat-group .chip.active'));
      }
      if (nextView === 'engines') {
        syncSlidingPill($('#log-tabs-group'), $('#log-tabs-group .chip.active'));
      }
    };

    runViewTransition(updateDom, after);

    if (nextView === 'downloads') {
      loadDownloads();
      startDownloadPoll();
    } else {
      stopDownloadPoll();
    }

    if (nextView === 'engines') {
      refreshStatus();
      loadNetworkAdapters();
      pollBootstrapStatus();
      connectLogStream(state.activeLogService);
    } else {
      disconnectLogStream();
      stopBootstrapPoll();
    }
  }

  // ---------- Status, Engines, Bootstrapper & Network Tuner ----------
  async function refreshStatus() {
    try {
      const snap = await api('/api/status');
      state.status = snap;
      updateTopbarChip(snap);
      renderEngines(snap);
      renderBootstrapCard(snap);
      $('#stat-up-cap').textContent = snap.uploadLimitKB ?? snap.uploadLimitKb ?? 500;
      $('#tmdb-setup-banner').hidden = !!snap.hasTmdbKey;
      const missingEngine = !snap.prowlarrInstalled || !snap.qbInstalled;
      $('#banner-open-engines').hidden = !missingEngine;
    } catch (e) {
      console.warn('status failed:', e);
    }
  }

  function updateTopbarChip(snap) {
    const running = snap.services.filter((s) => s.state?.kind === 'running').length;
    const starting = snap.services.filter((s) => s.state?.kind === 'starting').length;
    const sleeping = snap.services.filter((s) => s.state?.kind === 'sleeping').length;
    const crashed = snap.services.filter((s) => s.state?.kind === 'crashed').length;
    const dot = $('#chip-dot');
    const txt = $('#chip-text');
    dot.className = 'dot';
    if (crashed > 0) {
      dot.classList.add('danger');
      txt.textContent = `异常 ${running}/2`;
    } else if (running === snap.services.length && running > 0) {
      dot.classList.add('ok');
      txt.textContent = `运行 ${running}/2`;
    } else if (running > 0 || starting > 0) {
      dot.classList.add('warn');
      txt.textContent = starting > 0 ? `唤醒中 ${running}/2` : `按需 ${running}/2`;
    } else if (sleeping > 0) {
      dot.classList.add('sleep');
      txt.textContent = '自动休眠';
    } else {
      txt.textContent = '休眠 0/2';
    }
  }

  function renderBootstrapCard(snap) {
    const card = $('#bootstrap-card');
    const missing = !snap.prowlarrInstalled || !snap.qbInstalled || !snap.qbIniReady;
    card.hidden = !missing && $('#bootstrap-progress').hidden;
    if (snap.installDir && !$('#bootstrap-dir-input').value) {
      $('#bootstrap-dir-input').value = snap.installDir;
    }
    const pills = $('#bootstrap-pills');
    pills.innerHTML = [
      { label: 'Prowlarr', ok: snap.prowlarrInstalled },
      { label: 'qBittorrent', ok: snap.qbInstalled },
      { label: 'qB 便携配置', ok: snap.qbIniReady },
    ].map((p) => `<span class="spec-badge ${p.ok ? 'truehd' : ''}">${p.ok ? '✓' : '○'} ${p.label}</span>`).join('');
  }

  async function startBootstrapInstall() {
    const btn = $('#bootstrap-install-btn');
    const dir = $('#bootstrap-dir-input').value.trim();
    btn.disabled = true;
    try {
      await api('/api/bootstrap/install', {
        method: 'POST',
        body: JSON.stringify({ installDir: dir || null, prowlarr: true, qbittorrent: true }),
      });
      $('#bootstrap-progress').hidden = false;
      toast('已启动便携引擎一键部署');
      startBootstrapPoll();
    } catch (e) {
      toast(e.message, 'err');
      btn.disabled = false;
    }
  }

  async function pollBootstrapStatus() {
    try {
      const st = await api('/api/bootstrap/status');
      if (st.phase === 'idle') return;
      $('#bootstrap-card').hidden = false;
      $('#bootstrap-progress').hidden = false;
      $('#bootstrap-bar-fill').style.width = `${st.percent || 0}%`;
      $('#bootstrap-step-label').textContent = `${st.step || ''} · ${st.message || ''}`;
      $('#bootstrap-pct-label').textContent = `${st.percent || 0}%`;
      $('#bootstrap-log-viewer').textContent = (st.logs || []).join('\n');
      $('#bootstrap-install-btn').disabled = st.phase === 'running';
      if (st.phase === 'done') {
        stopBootstrapPoll();
        toast('便携引擎部署完成');
        refreshStatus();
        loadNetworkAdapters();
      } else if (st.phase === 'error') {
        stopBootstrapPoll();
      }
    } catch (_) {}
  }

  function startBootstrapPoll() {
    stopBootstrapPoll();
    pollBootstrapStatus();
    state.bootstrapTimer = setInterval(pollBootstrapStatus, 1100);
  }
  function stopBootstrapPoll() {
    if (state.bootstrapTimer) { clearInterval(state.bootstrapTimer); state.bootstrapTimer = null; }
  }

  async function loadNetworkAdapters() {
    const sumEl = $('#nic-summary');
    const listEl = $('#nic-list');
    try {
      const audit = await api('/api/network/adapters');
      const boundText = audit.boundInterface
        ? `当前已绑定：<strong style="color:var(--ok)">${esc(audit.boundInterface)}</strong>`
        : '当前绑定：<strong style="color:var(--warn)">未限定网卡（全部接口）</strong>';
      const tunText = audit.proxyTunDetected ? ' · 检测到代理 TUN 虚拟网卡' : '';
      sumEl.innerHTML = `${boundText}${tunText}`;

      const recBtn = $('#nic-bind-recommended-btn');
      recBtn.disabled = !audit.recommendedInterface;
      recBtn.textContent = audit.recommendedInterface
        ? `一键绑定推荐网卡 (${audit.recommendedInterface})`
        : '未检测到推荐物理网卡';

      if (!audit.adapters || !audit.adapters.length) {
        listEl.innerHTML = `<div class="empty-box" style="grid-column:1/-1;padding:20px">未扫描到活动 IPv4 网卡。</div>`;
        return;
      }

      listEl.innerHTML = audit.adapters.map((a) => {
        const isBound = audit.boundInterface && (
          audit.boundInterface.toLowerCase() === a.friendlyName.toLowerCase()
          || audit.boundInterface.toLowerCase() === a.id.toLowerCase()
        );
        return `
          <div class="nic-item ${isBound ? 'is-bound' : ''} ${a.isVirtual ? 'is-virtual' : ''}">
            <div class="nic-item-top">
              <span class="nic-item-name">${esc(a.friendlyName)}</span>
              <span class="spec-badge ${isBound ? 'truehd' : a.recommended ? 'uhd' : a.isVirtual ? 'dts' : ''}">
                ${isBound ? '已绑定' : a.recommended ? '推荐物理网卡' : a.isVirtual ? '虚拟 / TUN' : '物理网卡'}
              </span>
            </div>
            <div class="nic-item-desc" title="${esc(a.description)}">${esc(a.description || a.id)}</div>
            <div class="nic-item-foot">
              <span>${a.linkSpeedMbps > 0 ? `${a.linkSpeedMbps} Mbps` : '速率未知'}</span>
              ${!isBound && !a.isVirtual
                ? `<button type="button" class="btn btn-ghost btn-sm" data-bind-nic="${esc(a.friendlyName)}">绑定此网卡</button>`
                : ''}
            </div>
          </div>
        `;
      }).join('');

      $$('[data-bind-nic]', listEl).forEach((btn) => {
        btn.addEventListener('click', () => bindQbNic(btn.dataset.bindNic));
      });
    } catch (e) {
      sumEl.textContent = `网卡探测失败: ${e.message}`;
    }
  }

  async function bindQbNic(ifaceName = null) {
    try {
      const res = await api('/api/network/bind-qb', {
        method: 'POST',
        body: JSON.stringify({ interface: ifaceName }),
      });
      toast(res.message || '已绑定物理网卡');
      refreshStatus();
      loadNetworkAdapters();
    } catch (e) {
      toast(e.message, 'err');
    }
  }

  function renderEngines(snap) {
    const warnBox = $('#warnings-box');
    if (snap.warnings && snap.warnings.length > 0) {
      warnBox.hidden = false;
      warnBox.innerHTML = snap.warnings.map((w) => {
        const isPosix = w.includes('DiskIOType');
        const isNic = w.includes('物理网卡');
        return `
          <div class="warning-row">
            <span>⚠ ${esc(w)}</span>
            ${isPosix ? `<button type="button" class="btn btn-sm btn-primary" data-fix-posix>一键修复 Posix IO</button>` : ''}
            ${isNic ? `<button type="button" class="btn btn-sm btn-primary" data-fix-nic>一键绑定物理网卡</button>` : ''}
          </div>
        `;
      }).join('');
      $('[data-fix-posix]', warnBox)?.addEventListener('click', async () => {
        try {
          const res = await api('/api/fix-posix', { method: 'POST' });
          toast(res.message || '已修复 Posix IO');
          refreshStatus();
        } catch (e) {
          toast(e.message, 'err');
        }
      });
      $('[data-fix-nic]', warnBox)?.addEventListener('click', () => bindQbNic(null));
    } else {
      warnBox.hidden = true;
    }

    const cards = $('#engine-cards');
    const descMap = {
      prowlarr: '蓝光与整季剧集聚合索引器 · 搜索时按需冷启 · 闲置自动休眠',
      qbittorrent: '隐藏便携 BT 下载内核 · 物理网卡直连 · 防 PCDN 自动停种',
    };

    cards.innerHTML = snap.services.map((s) => {
      const kind = s.state?.kind || 'stopped';
      const isUp = kind === 'running' || kind === 'starting';
      const dotCls = kind === 'running' ? 'ok' : kind === 'starting' ? 'warn' : kind === 'crashed' ? 'danger' : kind === 'sleeping' ? 'sleep' : '';
      const badgeCls = kind === 'running' ? 'truehd' : kind === 'sleeping' ? 'sleep' : kind === 'crashed' ? 'dts' : '';
      const stateLabel = kind === 'running'
        ? '运行中'
        : kind === 'starting'
          ? '唤醒中...'
          : kind === 'stopping'
            ? '休眠中...'
            : kind === 'sleeping'
              ? '自动休眠 (0 MB)'
              : kind === 'crashed'
                ? '异常退出'
                : '待机停止 (0 MB)';
      const beamCls = kind === 'starting' ? 'beam-border beam-warn' : '';
      return `
        <article class="engine-card glass-plate ${beamCls}">
          <div class="engine-top">
            <div class="engine-name"><span class="dot ${dotCls}"></span><span>${esc(s.name)}</span></div>
            <span class="spec-badge ${badgeCls}">${stateLabel}</span>
          </div>
          <div style="font-size:13px;color:var(--text-muted)">${descMap[s.id] || ''}</div>
          <div class="engine-meta">
            <span>端口 <strong>:${s.port}</strong></span>
            <span>PID <strong>${s.pid ?? '—'}</strong></span>
            <span>自动休眠 <strong>${snap.idleSleepMins > 0 ? `${snap.idleSleepMins} 分钟` : '已关闭'}</strong></span>
          </div>
          <div class="engine-btns">
            ${isUp
              ? `<button type="button" class="btn btn-sm btn-glass" data-svc="${s.id}" data-act="sleep">立即休眠</button>
                 <button type="button" class="btn btn-sm btn-ghost" data-svc="${s.id}" data-act="restart">重启</button>`
              : `<button type="button" class="btn btn-sm btn-primary" data-svc="${s.id}" data-act="start">唤醒引擎</button>`}
            <button type="button" class="btn btn-sm btn-ghost" data-open-webui="${s.id}" data-webui-url="${esc(s.webuiUrl)}" data-running="${kind === 'running' ? '1' : '0'}">
              ${kind === 'running' ? '打开原版 WebUI ↗' : '唤醒并打开 WebUI ↗'}
            </button>
          </div>
        </article>
      `;
    }).join('');

    const mediaName = snap.mediaServerName || 'Jellyfin';
    const mediaOnline = !!snap.mediaServerOnline;
    const mediaUrl = snap.mediaServerUrl || 'http://127.0.0.1:8096';

    cards.innerHTML += `
      <article class="engine-card glass-plate">
        <div class="engine-top">
          <div class="engine-name"><span class="dot ${mediaOnline ? 'ok' : ''}"></span><span>本地影院与直落目录</span></div>
          <span class="spec-badge ${mediaOnline ? 'truehd' : ''}">${mediaOnline ? `${esc(mediaName)} 在线` : `${esc(mediaName)} 未检测`}</span>
        </div>
        <div class="engine-meta">
          <span>电影 <strong>${esc(snap.moviesDir || '未设置')}</strong></span>
          <span>剧集 <strong>${esc(snap.tvDir || '未设置')}</strong></span>
        </div>
        <div class="engine-btns">
          <a class="btn btn-sm btn-glass" href="${esc(mediaUrl)}" target="_blank" rel="noreferrer">打开 ${esc(mediaName)} ↗</a>
          <button type="button" class="btn btn-sm btn-ghost" id="eng-open-settings">修改目录与限速</button>
        </div>
      </article>
    `;

    $$('[data-svc]', cards).forEach((btn) => {
      btn.addEventListener('click', async () => {
        btn.disabled = true;
        try {
          await api(`/api/services/${btn.dataset.svc}/${btn.dataset.act}`, { method: 'POST' });
          toast(`${btn.dataset.svc} 操作已下发`);
          setTimeout(refreshStatus, 650);
        } catch (e) {
          toast(e.message, 'err');
        } finally {
          btn.disabled = false;
        }
      });
    });

    $$('[data-open-webui]', cards).forEach((btn) => {
      btn.addEventListener('click', async () => {
        const svc = btn.dataset.openWebui;
        const url = btn.dataset.webuiUrl;
        if (btn.dataset.running === '1') {
          window.open(url, '_blank', 'noopener,noreferrer');
          return;
        }
        const popup = window.open('about:blank', '_blank');
        if (popup) {
          popup.document.title = `正在唤醒 ${svc}...`;
          popup.document.body.style.cssText = 'margin:0;background:#000;color:#f5f5f7;font:15px/1.6 system-ui,sans-serif;display:grid;place-items:center;height:100vh;';
          popup.document.body.textContent = `⚡ 正在按需唤醒 ${svc}，就绪后自动跳转至 ${url} ...`;
        }
        btn.disabled = true;
        toast(`正在唤醒 ${svc}（约 1–3 秒）...`);
        try {
          await api(`/api/services/${svc}/wake`, { method: 'POST' });
          await refreshStatus();
          if (popup && !popup.closed) popup.location.href = url;
          else window.open(url, '_blank', 'noopener,noreferrer');
        } catch (e) {
          if (popup && !popup.closed) popup.close();
          toast(`唤醒失败: ${e.message}`, 'err');
        } finally {
          btn.disabled = false;
        }
      });
    });

    $('#eng-open-settings', cards)?.addEventListener('click', openSettingsDialog);
  }

  // ---------- SSE Live Logs ----------
  function disconnectLogStream() {
    if (state.logSource) {
      state.logSource.close();
      state.logSource = null;
    }
  }

  function renderLogViewer() {
    const box = $('#log-viewer');
    box.textContent = state.logLines.length
      ? state.logLines.join('\n')
      : '当前引擎无近期日志（或处于深度休眠状态）。';
    box.scrollTop = box.scrollHeight;
  }

  function connectLogStream(serviceId) {
    disconnectLogStream();
    state.activeLogService = serviceId;
    state.logLines = [];
    $$('[data-log]').forEach((b) => b.classList.toggle('active', b.dataset.log === serviceId));
    syncSlidingPill($('#log-tabs-group'), $('#log-tabs-group .chip.active'));
    renderLogViewer();

    const badge = $('#sse-live-badge');
    if (typeof EventSource === 'undefined') {
      badge.hidden = true;
      loadLogs(serviceId);
      return;
    }

    badge.hidden = false;
    const es = new EventSource(`/api/logs/${serviceId}/stream`);
    state.logSource = es;
    es.onmessage = (ev) => {
      try {
        const line = JSON.parse(ev.data);
        state.logLines.push(`[${line.stream}] ${line.line}`);
        if (state.logLines.length > 250) state.logLines.shift();
        renderLogViewer();
      } catch (_) {}
    };
    es.onerror = () => {
      if (state.logSource === es) {
        es.close();
        state.logSource = null;
        loadLogs(serviceId);
      }
    };
  }

  async function loadLogs(serviceId) {
    state.activeLogService = serviceId;
    $$('[data-log]').forEach((b) => b.classList.toggle('active', b.dataset.log === serviceId));
    try {
      const lines = await api(`/api/logs/${serviceId}`);
      state.logLines = (lines || []).map((l) => `[${l.stream}] ${l.line}`);
      renderLogViewer();
    } catch (e) {
      $('#log-viewer').textContent = `日志加载失败: ${e.message}`;
    }
  }

  async function clearLogs() {
    try {
      await api(`/api/logs/${state.activeLogService}/clear`, { method: 'POST' });
      state.logLines = [];
      renderLogViewer();
      toast('已清空当前引擎日志');
    } catch (e) {
      toast(e.message, 'err');
    }
  }

  // ---------- Artwork Picker & Card Registry ----------
  function indexCards(list) {
    (list || []).forEach((c) => {
      if (c && c.id != null) state.cardIndex.set(`${c.kind}:${c.id}`, c);
    });
  }

  function pickBackdrop(card, size = 'w780') {
    const pool = [];
    if (card.backdropPath) pool.push(card.backdropPath);
    if (Array.isArray(card.extraBackdrops)) {
      card.extraBackdrops.forEach((p) => { if (!pool.includes(p)) pool.push(p); });
    }
    if (!pool.length) return '';
    const idx = (state.artSeed + (card.id % 7)) % pool.length;
    return `${TMDB_IMG}/${size}${pool[idx]}`;
  }

  // ---------- Cinema Discover Home & Dual-Layer Crossfade Hero ----------
  async function loadHome() {
    const shelvesEl = $('#discover-shelves');
    shelvesEl.classList.remove('over-hero');
    shelvesEl.innerHTML = `<div class="page-shell"><div class="empty-box"><span class="spinner"></span>正在载入 4K 影院海报墙与官方片名 Logo...</div></div>`;
    try {
      const data = await api('/api/tmdb/home');
      state.home = data;
      indexCards(data.hero);
      indexCards(data.featuredLandscape);
      indexCards(data.trending);
      indexCards(data.movies);
      indexCards(data.tv);
      indexCards(data.topRated);

      if (!data.configured) {
        $('#tmdb-setup-banner').hidden = false;
        $('#hero-billboard').hidden = true;
        shelvesEl.innerHTML = '';
        return;
      }
      $('#tmdb-setup-banner').hidden = true;
      renderHero(data.hero || []);
      renderDiscoverShelves(data);
    } catch (e) {
      shelvesEl.innerHTML = `<div class="page-shell"><div class="empty-box">TMDB 加载失败：${esc(e.message)}</div></div>`;
    }
  }

  function renderHero(items) {
    const billboard = $('#hero-billboard');
    if (!items.length) { billboard.hidden = true; return; }
    billboard.hidden = false;
    state.heroIdx = 0;

    const dots = $('#hero-dots');
    dots.innerHTML = items.map((_, i) =>
      `<button type="button" class="hero-dot ${i === 0 ? 'active' : ''}" data-hero-idx="${i}" aria-label="推荐 ${i + 1}"></button>`
    ).join('');

    $$('.hero-dot', dots).forEach((d) => {
      d.addEventListener('click', () => {
        const nextIdx = Number(d.dataset.heroIdx);
        if (nextIdx === state.heroIdx) return;
        state.heroIdx = nextIdx;
        paintHero(items[state.heroIdx], true);
        resetHeroTimer(items);
      });
    });

    paintHero(items[0], false);
    resetHeroTimer(items);
  }

  async function paintHero(item, animate = true) {
    if (!item) return;
    const seq = ++state.heroSeq;
    const bgUrl = pickBackdrop(item, 'w1280');
    const inner = $('#hero-inner');

    if (animate) inner.classList.add('is-transitioning');
    await preloadImage(bgUrl);
    if (seq !== state.heroSeq) return;

    // Crossfade A/B layers with fresh Ken Burns motion
    const nextLayer = state.heroLayer === 'a' ? 'b' : 'a';
    const nextEl = $(`#hero-bg-${nextLayer}`);
    const prevEl = $(`#hero-bg-${state.heroLayer}`);
    if (bgUrl) nextEl.style.backgroundImage = `url(${bgUrl})`;
    nextEl.classList.remove('is-active');
    void nextEl.offsetWidth;
    nextEl.classList.add('is-active');
    prevEl.classList.remove('is-active');
    state.heroLayer = nextLayer;

    $('#hero-eyebrow').textContent = item.kind === 'tv' ? 'FEATURED SERIES · 4K' : 'FEATURED IN 4K BLU-RAY';

    const logoSlot = $('#hero-logo-slot');
    if (item.logoPath) {
      logoSlot.innerHTML = `<img class="hero-logo-img reveal-img" src="${TMDB_IMG}/w500${item.logoPath}" alt="${esc(item.title)}" />`;
      wireRevealImages(logoSlot);
    } else {
      logoSlot.innerHTML = `<h2 class="hero-title-fallback">${esc(item.title)}</h2>`;
    }

    const kindText = item.kind === 'tv' ? '整季剧集' : '院线电影';
    $('#hero-meta').innerHTML = `
      <span class="meta-micro">4K UHD</span>
      ${item.year ? `<span>${esc(item.year)}</span><span>·</span>` : ''}
      <span>${kindText}</span>
      ${item.rating > 0 ? `<span>·</span><span class="meta-star">★ ${item.rating.toFixed(1)}</span>` : ''}
      ${item.originalTitle && item.originalTitle !== item.title ? `<span>·</span><span>${esc(item.originalTitle)}</span>` : ''}
    `;

    $('#hero-overview').textContent = item.overview || '探索该片 4K 蓝光原盘、杜比视界与全景声片源。';
    $$('.hero-dot').forEach((d, idx) => d.classList.toggle('active', idx === state.heroIdx));

    requestAnimationFrame(() => inner.classList.remove('is-transitioning'));

    $('#hero-find-btn').onclick = () => openTitleDetail(item.kind, item.id, true);
    $('#hero-detail-btn').onclick = () => openTitleDetail(item.kind, item.id, false);
  }

  function resetHeroTimer(items) {
    clearInterval(state.heroTimer);
    if (items.length <= 1 || state.heroPaused) return;
    state.heroTimer = setInterval(() => {
      if (state.view !== 'discover' || document.hidden || $('#detail-dialog').open || state.heroPaused) return;
      state.heroIdx = (state.heroIdx + 1) % items.length;
      paintHero(items[state.heroIdx], true);
    }, 9000);
  }

  function toggleHeroPause() {
    state.heroPaused = !state.heroPaused;
    const btn = $('#hero-pause-btn');
    if (state.heroPaused) {
      clearInterval(state.heroTimer);
      btn.title = '继续轮播';
      btn.setAttribute('aria-label', '继续轮播');
      btn.innerHTML = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5v14l11-7z"/></svg>';
    } else {
      btn.title = '暂停轮播';
      btn.setAttribute('aria-label', '暂停轮播');
      btn.innerHTML = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/></svg>';
      resetHeroTimer(state.home?.hero || []);
    }
  }

  // ---------- Cards (3D Tilt + Clearlogo Parallax + Blur-Up Reveal) ----------
  function cardHtml(card, mode = 'landscape', idx = 0) {
    const isPortrait = mode === 'portrait' || card.kind === 'person';
    const artUrl = isPortrait
      ? (card.posterPath ? `${TMDB_IMG}/w342${card.posterPath}` : '')
      : (pickBackdrop(card, 'w780') || (card.posterPath ? `${TMDB_IMG}/w500${card.posterPath}` : ''));

    const subParts = [];
    if (card.year) subParts.push(card.year);
    if (card.rating > 0) subParts.push(`★ ${card.rating.toFixed(1)}`);
    if (!subParts.length) subParts.push(card.kind === 'tv' ? '剧集' : card.kind === 'person' ? '影人' : '电影');

    return `
      <button type="button" class="tv-card ${isPortrait ? 'portrait' : ''}" style="--ci:${idx}" data-kind="${esc(card.kind)}" data-id="${card.id}">
        <div class="card-frame">
          ${artUrl
            ? `<img class="card-art reveal-img" src="${artUrl}" alt="${esc(card.title)}" loading="lazy" decoding="async" />`
            : `<div class="card-placeholder">${esc(card.title)}</div>`}
          <div class="card-sheen"></div>
          ${!isPortrait ? '<div class="card-scrim"></div>' : ''}
          ${!isPortrait && card.logoPath
            ? `<img class="card-logo reveal-img" src="${TMDB_IMG}/w300${card.logoPath}" alt="" loading="lazy" decoding="async" />`
            : ''}
        </div>
        <div class="card-caption">
          <div class="card-title">${esc(card.title)}</div>
          <div class="card-sub">${esc(subParts.join(' · '))}</div>
        </div>
      </button>
    `;
  }

  function updateEdgeFade(row) {
    row.toggleAttribute('data-fade-left', row.scrollLeft > 12);
    row.toggleAttribute('data-fade-right', row.scrollLeft + row.clientWidth < row.scrollWidth - 12);
  }

  function wireCards(root) {
    wireRevealImages(root);

    $$('.tv-card', root).forEach((cardEl) => {
      const frame = $('.card-frame', cardEl);
      if (frame && !REDUCED_MOTION.matches) {
        let rafId = 0;
        let lastEv = null;
        frame.addEventListener('pointerenter', () => cardEl.classList.add('is-tilting'));
        frame.addEventListener('pointermove', (ev) => {
          lastEv = ev;
          if (rafId) return;
          rafId = requestAnimationFrame(() => {
            rafId = 0;
            if (!lastEv) return;
            const r = frame.getBoundingClientRect();
            const px = (lastEv.clientX - r.left) / r.width;
            const py = (lastEv.clientY - r.top) / r.height;
            const nx = (px - 0.5) * 2;
            const ny = (py - 0.5) * 2;
            frame.style.setProperty('--mx', `${(px * 100).toFixed(1)}%`);
            frame.style.setProperty('--my', `${(py * 100).toFixed(1)}%`);
            frame.style.setProperty('--rx', `${(-ny * 3.2).toFixed(2)}deg`);
            frame.style.setProperty('--ry', `${(nx * 3.2).toFixed(2)}deg`);
            frame.style.setProperty('--lx', `${(-nx * 5).toFixed(1)}px`);
            frame.style.setProperty('--ly', `${(-ny * 4).toFixed(1)}px`);
          });
        }, { passive: true });
        frame.addEventListener('pointerleave', () => {
          cardEl.classList.remove('is-tilting');
          frame.style.setProperty('--rx', '0deg');
          frame.style.setProperty('--ry', '0deg');
          frame.style.setProperty('--lx', '0px');
          frame.style.setProperty('--ly', '0px');
        });
      }

      cardEl.addEventListener('click', () => {
        $$('.tv-card.vt-active').forEach((el) => el.classList.remove('vt-active'));
        cardEl.classList.add('vt-active');
        const kind = cardEl.dataset.kind;
        const id = Number(cardEl.dataset.id);
        if (kind === 'person') openPersonDetail(id);
        else openTitleDetail(kind, id, false);
      });
    });
  }

  function renderDiscoverShelves(data) {
    const root = $('#discover-shelves');
    const hasHero = (data.hero || []).length > 0;
    root.classList.toggle('over-hero', hasHero);

    const shelves = [
      { title: '精选 4K 剧照推荐', mode: 'landscape', items: data.featuredLandscape || [] },
      { title: '按流媒体与影业厂牌探索', mode: 'brands', items: [] },
      { title: '热门整季剧集', mode: 'landscape', items: (data.tv || []).filter((c) => c.backdropPath) },
      { title: '院线高分电影', mode: 'portrait', items: data.movies || [] },
      { title: '影史殿堂 · 必收蓝光原盘', mode: 'portrait', items: data.topRated || [] },
    ];

    root.innerHTML = shelves.map((s, idx) => {
      if (s.mode === 'brands') {
        return `
          <section class="shelf-section">
            <div class="section-head"><h2>${esc(s.title)}</h2></div>
            <div class="brand-strip">
              ${Object.entries(BRAND_LABELS).map(([k, label]) =>
                `<button type="button" class="brand-tile" data-open-brand="${k}">${esc(label)}</button>`
              ).join('')}
            </div>
          </section>
        `;
      }
      if (!s.items.length) return '';
      return `
        <section class="shelf-section">
          <div class="section-head"><h2>${esc(s.title)}</h2></div>
          <div class="shelf-wrap">
            <button type="button" class="shelf-nav prev" data-scroll-dir="-1" data-shelf="${idx}" aria-label="向左滚动">‹</button>
            <div class="shelf-row" id="shelf-row-${idx}">
              ${s.items.map((item, i) => cardHtml(item, s.mode, i)).join('')}
            </div>
            <button type="button" class="shelf-nav next" data-scroll-dir="1" data-shelf="${idx}" aria-label="向右滚动">›</button>
          </div>
        </section>
      `;
    }).join('');

    $$('.shelf-row', root).forEach((row) => {
      updateEdgeFade(row);
      row.addEventListener('scroll', () => updateEdgeFade(row), { passive: true });
    });

    $$('.shelf-nav', root).forEach((btn) => {
      btn.addEventListener('click', () => {
        const row = $(`#shelf-row-${btn.dataset.shelf}`);
        const dir = Number(btn.dataset.scrollDir);
        row.scrollBy({ left: dir * Math.max(540, row.clientWidth * 0.78), behavior: 'smooth' });
      });
    });

    $$('[data-open-brand]', root).forEach((b) => {
      b.addEventListener('click', () => loadBrandView(b.dataset.openBrand));
    });

    wireCards(root);
  }

  // ---------- Studio Brand Discovery (with View Transition + Card Stagger) ----------
  async function loadBrandView(brandKey) {
    if (state.view !== 'discover') switchView('discover');
    closeSidebar(true);

    const grid = $('#brand-result-grid');
    runViewTransition(() => {
      $$('.side-brand').forEach((b) => b.classList.toggle('active', b.dataset.brand === brandKey));
      $$('.side-item[data-view]').forEach((b) => b.classList.remove('active'));
      $('#hero-billboard').hidden = true;
      $('#discover-shelves').hidden = true;
      $('#brand-result-section').hidden = false;
      $('#switch-to-direct-search').hidden = true;
      $('#brand-result-heading').textContent = BRAND_LABELS[brandKey] || brandKey;
      grid.classList.remove('stagger-cards');
      grid.innerHTML = `<div class="empty-box" style="grid-column:1/-1"><span class="spinner"></span>正在载入厂牌片单与官方 Logo...</div>`;
    }, syncSidebarPill);

    try {
      const cards = await api(`/api/tmdb/brand/${brandKey}`);
      indexCards(cards);
      grid.classList.add('stagger-cards');
      grid.innerHTML = cards.map((c, i) => cardHtml(c, 'landscape', i)).join('');
      wireCards(grid);
    } catch (e) {
      grid.innerHTML = `<div class="empty-box" style="grid-column:1/-1">加载失败：${esc(e.message)}</div>`;
    }
  }

  function clearBrandOrSearchSection() {
    runViewTransition(() => {
      $('#brand-result-section').hidden = true;
      $('#discover-shelves').hidden = false;
      if (state.home?.hero?.length) $('#hero-billboard').hidden = false;
      $$('.side-brand').forEach((b) => b.classList.remove('active'));
      $$('.side-item[data-view="discover"]').forEach((b) => b.classList.add('active'));
    }, syncSidebarPill);
  }

  // ---------- Spotlight Search Dialog (with Keyboard ↑/↓ Navigation) ----------
  function openSpotlight() {
    closeSidebar(true);
    state.spotlightIdx = -1;
    const dlg = $('#spotlight-dialog');
    if (!dlg.open) dlg.showModal();
    const inp = $('#spotlight-input');
    inp.focus();
    inp.select();
  }

  function highlightSpotlightRow(nextIdx) {
    const rows = $$('.sp-row', $('#spotlight-results'));
    if (!rows.length) { state.spotlightIdx = -1; return; }
    state.spotlightIdx = ((nextIdx % rows.length) + rows.length) % rows.length;
    rows.forEach((r, i) => r.classList.toggle('sp-active', i === state.spotlightIdx));
    rows[state.spotlightIdx]?.scrollIntoView({ block: 'nearest' });
  }

  async function runSpotlightQuery(q) {
    const trimmed = q.trim();
    state.lastSearchQuery = trimmed;
    state.spotlightIdx = -1;
    const box = $('#spotlight-results');
    if (!trimmed) {
      box.innerHTML = `
        <div class="spotlight-hints">
          <span class="hint-label">快捷厂牌：</span>
          ${Object.entries(BRAND_LABELS).slice(0, 5).map(([k, l]) =>
            `<button type="button" class="chip" data-sp-brand="${k}">${esc(l.split(' ')[0])}</button>`
          ).join('')}
        </div>
      `;
      wireSpotlightBrandChips();
      return;
    }

    if (!state.status?.hasTmdbKey) {
      box.innerHTML = `<div style="font-size:13px;color:var(--text-muted);padding:8px 0">未配置 TMDB Key，按回车将直接用 Prowlarr 搜索「${esc(trimmed)}」。</div>`;
      return;
    }

    box.innerHTML = `<div style="padding:14px 4px;color:var(--text-muted);font-size:13px"><span class="spinner"></span>正在检索「${esc(trimmed)}」...</div>`;
    try {
      const items = await api(`/api/tmdb/search?q=${encodeURIComponent(trimmed)}`);
      indexCards(items);
      if (!items.length) {
        box.innerHTML = `<div style="padding:14px 4px;color:var(--text-muted);font-size:13px">TMDB 无匹配结果，可点右侧「直搜种子」用 Prowlarr 检索。</div>`;
        return;
      }
      box.innerHTML = `<div class="spotlight-list">${items.slice(0, 8).map((c) => {
        const img = c.posterPath ? `${TMDB_IMG}/w185${c.posterPath}` : '';
        const kLabel = c.kind === 'tv' ? '剧集' : c.kind === 'person' ? '影人' : '电影';
        return `
          <button type="button" class="sp-row" data-sp-kind="${esc(c.kind)}" data-sp-id="${c.id}">
            ${img ? `<img class="sp-thumb reveal-img" src="${img}" alt="" />` : `<div class="sp-thumb"></div>`}
            <div>
              <div class="sp-title">${esc(c.title)}</div>
              <div class="sp-meta">${kLabel}${c.year ? ` · ${esc(c.year)}` : ''}${c.rating > 0 ? ` · ★ ${c.rating.toFixed(1)}` : ''}${c.originalTitle && c.originalTitle !== c.title ? ` · ${esc(c.originalTitle)}` : ''}</div>
            </div>
          </button>
        `;
      }).join('')}</div>`;
      wireRevealImages(box);

      $$('.sp-row', box).forEach((row) => {
        row.addEventListener('click', async () => {
          await closeDialog($('#spotlight-dialog'));
          const k = row.dataset.spKind, id = Number(row.dataset.spId);
          if (k === 'person') openPersonDetail(id);
          else openTitleDetail(k, id, false);
        });
      });
    } catch (e) {
      box.innerHTML = `<div style="padding:12px 4px;color:var(--danger);font-size:13px">${esc(e.message)}</div>`;
    }
  }

  function wireSpotlightBrandChips() {
    $$('[data-sp-brand]', $('#spotlight-dialog')).forEach((c) => {
      c.addEventListener('click', async () => {
        await closeDialog($('#spotlight-dialog'));
        loadBrandView(c.dataset.spBrand);
      });
    });
  }

  // ---------- Cinema Title / Person Detail Modal (True Shared-Element View Transition) ----------
  function buildDetailShellHtml(d, isLoadingExtra) {
    const backdrop = d.backdropPath ? `${TMDB_IMG}/w1280${d.backdropPath}` : '';
    const poster = d.posterPath ? `${TMDB_IMG}/w342${d.posterPath}` : '';
    const isTv = d.kind === 'tv';
    const defaultQuery = isTv
      ? `${d.originalTitle || d.title} S01`
      : `${d.originalTitle || d.title} ${d.year || ''}`.trim();

    return `
      <div class="detail-hero" id="detail-hero-el" style="${backdrop ? `background-image:url(${backdrop})` : ''}">
        <div class="detail-hero-scrim"></div>
        <div class="detail-hero-inner">
          ${poster ? `<img class="detail-poster" src="${poster}" alt="${esc(d.title)}" />` : ''}
          <div class="detail-heading-col">
            ${d.logoPath
              ? `<img class="detail-logo" src="${TMDB_IMG}/w500${d.logoPath}" alt="${esc(d.title)}" />
                 <h2 class="sr-only" id="detail-title" tabindex="-1">${esc(d.title)}</h2>`
              : `<h2 class="detail-title" id="detail-title" tabindex="-1">${esc(d.title)}</h2>`}
            ${d.originalTitle && d.originalTitle !== d.title ? `<div class="detail-orig">${esc(d.title)} · ${esc(d.originalTitle)}</div>` : ''}
            <div class="detail-facts" id="detail-facts-row">
              <span class="meta-micro">4K UHD</span>
              <span class="meta-star">★ ${(d.rating || 0).toFixed(1)}</span>
              ${d.year ? `<span>· ${esc(d.year)}</span>` : ''}
              ${d.runtime ? `<span>· ${d.runtime} 分钟</span>` : ''}
              ${(d.genres || []).slice(0, 3).map((g) => `<span>· ${esc(g)}</span>`).join('')}
              ${d.trailerKey ? `<a class="btn btn-sm btn-glass" href="https://www.youtube.com/watch?v=${esc(d.trailerKey)}" target="_blank" rel="noreferrer">▶ 预告片</a>` : ''}
            </div>
          </div>
        </div>
      </div>

      <div class="detail-content">
        ${d.overview ? `<p class="detail-overview" id="detail-overview-el">${esc(d.overview)}</p>` : '<p class="detail-overview" id="detail-overview-el" hidden></p>'}
        <div id="detail-cast-slot">
          ${isLoadingExtra ? `<div style="font-size:12.5px;color:var(--text-faint)"><span class="spinner"></span>正在载入主创与分季信息...</div>` : ''}
        </div>
        <div>
          <div class="detail-section-title">
            <span>4K 蓝光片源（LG OLED C5 音画评分）</span>
            <span style="font-size:12px;font-weight:400;color:var(--text-muted)">直落：${esc(mediaDirFor(isTv))}</span>
          </div>
          <div id="detail-seasons-slot"></div>
          <form class="detail-search-bar" id="detail-search-form">
            <input type="search" id="detail-search-input" class="field-input" value="${esc(defaultQuery)}" />
            <button type="submit" class="btn btn-primary btn-sm">搜索 4K 蓝光</button>
          </form>
          <div class="detail-filter-row" id="detail-filter-row" hidden>
            <div class="filter-pills-row">
              <button type="button" class="filter-pill" id="detail-filter-magnet" data-on="false">仅磁力</button>
              <button type="button" class="filter-pill" id="detail-filter-dts" data-on="false">隐藏纯 DTS</button>
            </div>
            <span class="subbar-hint" id="detail-search-meta"></span>
          </div>
          <div id="detail-releases" class="release-list">
            <div class="empty-box">点击「搜索 4K 蓝光」自动冷启 Prowlarr，并按杜比视界 + TrueHD Atmos 自动排序。</div>
          </div>
        </div>
      </div>
    `;
  }

  async function openTitleDetail(kind, id, autoSearch = false) {
    const dialog = $('#detail-dialog');
    const body = $('#detail-body');
    const cached = state.cardIndex.get(`${kind}:${id}`);

    // L1: Immediately hydrate with cached card so View Transition morphs active-poster seamlessly!
    // Remove .vt-active from source card INSIDE the transition callback so old snapshot has the card
    // and new snapshot has ONLY .detail-poster (never two simultaneous active-poster elements).
    const showModalNow = () => {
      $$('.tv-card.vt-active').forEach((el) => el.classList.remove('vt-active'));
      if (cached) {
        body.innerHTML = buildDetailShellHtml(cached, true);
      } else {
        body.innerHTML = `<div class="empty-box" style="margin:40px"><span class="spinner"></span>正在载入影片详情...</div>`;
      }
      if (!dialog.open) dialog.showModal();
    };

    if (!dialog.open) {
      runViewTransition(showModalNow, () => {
        $('#detail-title', body)?.focus({ preventScroll: true });
      });
    } else {
      showModalNow();
    }

    try {
      const d = await api(`/api/tmdb/title/${kind}/${id}`);
      const isTv = d.kind === 'tv';
      const firstSeasonNum = (isTv && d.seasons && d.seasons.length > 0) ? d.seasons[0].seasonNumber : 1;
      const firstSeasonCode = `S${String(firstSeasonNum).padStart(2, '0')}`;
      const defaultQuery = isTv
        ? `${d.originalTitle || d.title} ${firstSeasonCode}`
        : `${d.originalTitle || d.title} ${d.year || ''}`.trim();

      if (!cached) {
        body.innerHTML = buildDetailShellHtml(d, false);
        $('#detail-title', body)?.focus({ preventScroll: true });
      } else {
        // Softly enrich already-mounted shell without snapping/re-rendering poster!
        const heroEl = $('#detail-hero-el', body);
        if (heroEl && d.backdropPath) heroEl.style.backgroundImage = `url(${TMDB_IMG}/w1280${d.backdropPath})`;
        const factsEl = $('#detail-facts-row', body);
        if (factsEl) {
          factsEl.innerHTML = `
            <span class="meta-micro">4K UHD</span>
            <span class="meta-star">★ ${(d.rating || 0).toFixed(1)}</span>
            ${d.year ? `<span>· ${esc(d.year)}</span>` : ''}
            ${d.runtime ? `<span>· ${d.runtime} 分钟</span>` : ''}
            ${(d.genres || []).slice(0, 3).map((g) => `<span>· ${esc(g)}</span>`).join('')}
            ${d.trailerKey ? `<a class="btn btn-sm btn-glass" href="https://www.youtube.com/watch?v=${esc(d.trailerKey)}" target="_blank" rel="noreferrer">▶ 预告片</a>` : ''}
          `;
        }
        const ovEl = $('#detail-overview-el', body);
        if (ovEl && d.overview) {
          ovEl.textContent = d.overview;
          ovEl.hidden = false;
        }
        const searchInp = $('#detail-search-input', body);
        if (searchInp) searchInp.value = defaultQuery;
      }

      // Populate Cast with soft fade
      const castItems = [];
      if (d.director) castItems.push({ ...d.director, character: '导演' });
      (d.cast || []).forEach((c) => castItems.push(c));
      const castSlot = $('#detail-cast-slot', body);
      if (castSlot) {
        castSlot.innerHTML = castItems.length > 0 ? `
          <div class="detail-fade-in">
            <div class="detail-section-title">主创与演职员</div>
            <div class="cast-row">
              ${castItems.map((p) => `
                <button type="button" class="cast-pill" data-person-id="${p.id}">
                  ${p.profilePath
                    ? `<img class="cast-avatar reveal-img" src="${TMDB_IMG}/w185${p.profilePath}" alt="${esc(p.name)}" loading="lazy" />`
                    : `<span class="cast-avatar" style="display:grid;place-items:center;font-size:12px;color:var(--text-muted)">👤</span>`}
                  <div>
                    <div class="cast-name">${esc(p.name)}</div>
                    <div class="cast-role">${esc(p.character || '')}</div>
                  </div>
                </button>
              `).join('')}
            </div>
          </div>
        ` : '';
        wireRevealImages(castSlot);
      }

      // Dynamic Season Pills (no hardcoded S01 or 10-season truncation) + Sliding Pill
      const seasonsSlot = $('#detail-seasons-slot', body);
      if (seasonsSlot && isTv && d.seasons && d.seasons.length > 0) {
        seasonsSlot.innerHTML = `
          <div class="season-pills sliding-group detail-fade-in" id="detail-season-group">
            <div class="sliding-pill chip-pill" aria-hidden="true"></div>
            ${d.seasons.map((s, idx) => {
              const code = `S${String(s.seasonNumber).padStart(2, '0')}`;
              return `<button type="button" class="chip ${idx === 0 ? 'active' : ''}" data-season-q="${esc(d.originalTitle || d.title)} ${code}">第 ${s.seasonNumber} 季 (${code})</button>`;
            }).join('')}
            <button type="button" class="chip" data-season-q="${esc(d.originalTitle || d.title)} Complete">全季合集</button>
          </div>
        `;
        const seasonGroup = $('#detail-season-group', seasonsSlot);
        requestAnimationFrame(() => syncSlidingPill(seasonGroup, $('.chip.active', seasonGroup)));
        $$('[data-season-q]', seasonGroup).forEach((sBtn) => {
          sBtn.addEventListener('click', () => {
            $$('[data-season-q]', seasonGroup).forEach((b) => b.classList.remove('active'));
            sBtn.classList.add('active');
            syncSlidingPill(seasonGroup, sBtn);
            $('#detail-search-input', body).value = sBtn.dataset.seasonQ;
            runDetailReleaseSearch(sBtn.dataset.seasonQ, 'tv');
          });
        });
      }

      $$('[data-person-id]', body).forEach((pBtn) => {
        pBtn.addEventListener('click', () => openPersonDetail(Number(pBtn.dataset.personId)));
      });

      const form = $('#detail-search-form', body);
      if (form) {
        form.onsubmit = (ev) => {
          ev.preventDefault();
          runDetailReleaseSearch($('#detail-search-input', body).value.trim(), isTv ? 'tv' : 'movies');
        };
      }
      state.detailResults = [];
      state.detailFilters = { magnetOnly: false, hideDts: false };
      const detailMagBtn = $('#detail-filter-magnet', body);
      const detailDtsBtn = $('#detail-filter-dts', body);
      if (detailMagBtn) {
        detailMagBtn.onclick = () => {
          state.detailFilters.magnetOnly = !state.detailFilters.magnetOnly;
          detailMagBtn.dataset.on = String(state.detailFilters.magnetOnly);
          applyDetailFilters();
        };
      }
      if (detailDtsBtn) {
        detailDtsBtn.onclick = () => {
          state.detailFilters.hideDts = !state.detailFilters.hideDts;
          detailDtsBtn.dataset.on = String(state.detailFilters.hideDts);
          applyDetailFilters();
        };
      }

      if (autoSearch) runDetailReleaseSearch(defaultQuery, isTv ? 'tv' : 'movies');
    } catch (e) {
      body.innerHTML = `<div class="empty-box" style="margin:40px">详情加载失败：${esc(e.message)}</div>`;
    }
  }

  async function openPersonDetail(personId) {
    const dialog = $('#detail-dialog');
    const body = $('#detail-body');
    body.innerHTML = `<div class="empty-box" style="margin:40px"><span class="spinner"></span>正在载入影人作品集...</div>`;
    if (!dialog.open) dialog.showModal();

    try {
      const p = await api(`/api/tmdb/person/${personId}`);
      indexCards(p.knownFor);
      const avatar = p.profilePath ? `${TMDB_IMG}/w342${p.profilePath}` : '';
      const heroBg = p.knownFor?.[0]?.backdropPath ? `${TMDB_IMG}/w1280${p.knownFor[0].backdropPath}` : '';
      body.innerHTML = `
        <div class="detail-hero" style="${heroBg ? `background-image:url(${heroBg})` : ''}">
          <div class="detail-hero-scrim"></div>
          <div class="detail-hero-inner">
            ${avatar ? `<img class="detail-poster" src="${avatar}" alt="${esc(p.name)}" />` : ''}
            <div class="detail-heading-col">
              <div class="eyebrow">${esc(p.department || 'FILMOGRAPHY')}</div>
              <h2 class="detail-title" id="detail-title" tabindex="-1">${esc(p.name)}</h2>
              <div class="detail-facts">
                ${p.birthday ? `<span>生于 ${esc(p.birthday)}</span>` : ''}
                ${p.placeOfBirth ? `<span>· ${esc(p.placeOfBirth)}</span>` : ''}
              </div>
            </div>
          </div>
        </div>
        <div class="detail-content detail-fade-in">
          ${p.biography ? `<p class="detail-overview">${esc(p.biography.slice(0, 420))}${p.biography.length > 420 ? '…' : ''}</p>` : ''}
          <div>
            <div class="detail-section-title">代表作品</div>
            <div class="poster-grid stagger-cards" id="person-filmography">
              ${(p.knownFor || []).map((c, i) => cardHtml(c, 'portrait', i)).join('')}
            </div>
          </div>
        </div>
      `;
      $('#detail-title', body)?.focus({ preventScroll: true });
      wireCards($('#person-filmography', body));
    } catch (e) {
      body.innerHTML = `<div class="empty-box" style="margin:40px">影人加载失败：${esc(e.message)}</div>`;
    }
  }

  async function runDetailReleaseSearch(query, targetCategory) {
    const listEl = $('#detail-releases');
    const filterRow = $('#detail-filter-row');
    if (!query) return;
    state.detailTargetCat = targetCategory;
    if (filterRow) filterRow.hidden = true;
    listEl.innerHTML = `<div class="empty-box"><span class="spinner"></span>正在唤醒 Prowlarr 并检索「${esc(query)}」...</div>`;
    try {
      const catParam = targetCategory === 'tv' ? 'all' : 'movie';
      const items = await api(`/api/search?q=${encodeURIComponent(query)}&category=${catParam}`);
      state.detailResults = items;
      if (filterRow) filterRow.hidden = items.length === 0;
      applyDetailFilters();
      refreshStatus();
    } catch (e) {
      listEl.innerHTML = `<div class="empty-box">搜索失败：${esc(e.message)}</div>`;
    }
  }

  function applyDetailFilters() {
    const listEl = $('#detail-releases');
    if (!listEl) return;
    const all = state.detailResults || [];
    const filtered = all.filter((r) => {
      if (state.detailFilters.magnetOnly && !releaseHasMagnet(r)) return false;
      if (state.detailFilters.hideDts && !r.lgC5Good) return false;
      return true;
    });
    const metaEl = $('#detail-search-meta');
    if (metaEl) {
      const magCount = all.filter(releaseHasMagnet).length;
      const torOnly = all.length - magCount;
      metaEl.textContent = `共 ${all.length} 项 (${magCount} 含磁力 / ${torOnly} 纯种子) · 显示 ${filtered.length} 项`;
    }
    renderReleaseCards(listEl, filtered, state.detailTargetCat, () => applyDetailFilters());
  }

  // ---------- Releases & Direct Search ----------
  function releaseHasMagnet(r) {
    return Boolean(r.hasMagnet || r.linkType === 'magnet' || r.magnetUrl);
  }

  function releaseHasTorrent(r) {
    return Boolean(r.hasTorrent || r.downloadUrl);
  }

  function protocolTagHtml(r) {
    const hasMag = releaseHasMagnet(r);
    const hasTor = releaseHasTorrent(r);
    if (hasMag && hasTor) return '<span class="rel-tag proto-magnet">Magnet / Torrent</span>';
    if (hasMag) return '<span class="rel-tag proto-magnet">Magnet</span>';
    return '<span class="rel-tag proto-torrent">Torrent</span>';
  }

  function buildReleaseRowHtml(r, idx, isPrimaryGroup, forcedCategory) {
    const b = r.badges || {};
    const grabbed = state.grabbedGuids.has(r.guid);
    const targetCat = forcedCategory || (r.isTv ? 'tv' : 'movies');
    const isTopPick = isPrimaryGroup && idx === 0 && r.lgC5Good && r.lgC5Score >= 2000;
    const resLabel = b.resolution && b.remux
      ? `${b.resolution} REMUX`
      : b.resolution || (b.remux ? 'REMUX' : '');
    const audioLabel = b.truehd
      ? `TrueHD${b.atmos ? ' Atmos' : ''}`
      : b.ddp
        ? `DD+${b.atmos ? ' Atmos' : ''}`
        : '';

    return `
      <article class="release-row ${isTopPick ? 'is-top-pick' : ''}">
        <div class="release-main">
          <div class="release-title">${esc(r.title)}</div>
          <div class="release-meta">
            ${isTopPick ? '<span class="rel-tag pick">首选直出</span>' : ''}
            ${protocolTagHtml(r)}
            ${resLabel ? `<span class="rel-tag spec">${esc(resLabel)}</span>` : ''}
            ${b.dolbyVision ? '<span class="rel-tag gold">Dolby Vision</span>' : b.hdr ? '<span class="rel-tag gold">HDR</span>' : ''}
            ${audioLabel ? `<span class="rel-tag spec">${esc(audioLabel)}</span>` : ''}
            ${b.pureDts ? '<span class="rel-tag dts">纯 DTS</span>' : ''}
            <span class="rel-indexer">${esc(r.indexer)}</span>
          </div>
        </div>
        <div class="release-metrics">
          <span class="release-size">${fmtBytes(r.sizeBytes)}</span>
          <span class="release-seeders">
            <span class="seeder-dot ${r.seeders < 20 ? 'low' : ''}"></span>
            <span>${r.seeders} 做种</span>
          </span>
        </div>
        <div class="release-actions">
          ${grabbed
            ? '<button type="button" class="btn btn-sm btn-glass" data-goto-downloads>已推送 · 看队列 →</button>'
            : `<button type="button" class="btn btn-sm ${isTopPick ? 'btn-primary' : 'btn-glass'}" data-grab-idx="${idx}" data-grab-group="${isPrimaryGroup ? 'good' : 'dts'}" data-grab-cat="${targetCat}">
                ${targetCat === 'tv' ? '下到剧集' : '下到电影'}
              </button>`}
        </div>
      </article>
    `;
  }

  function renderReleaseCards(container, items, forcedCategory = null, onUpdated = null) {
    if (!items || !items.length) {
      container.innerHTML = `<div class="empty-box">未找到匹配的片源，可尝试放宽筛选条件或精简片名重试。</div>`;
      return;
    }

    const goodItems = items.filter((r) => r.lgC5Good);
    const dtsItems = items.filter((r) => !r.lgC5Good);

    let html = '';
    if (goodItems.length) {
      html += `<div class="release-group">${goodItems.map((r, i) => buildReleaseRowHtml(r, i, true, forcedCategory)).join('')}</div>`;
    }
    if (dtsItems.length) {
      html += `
        <div class="release-dts-section">
          <div class="release-dts-head">
            <span>纯 DTS 音轨（LG OLED C5 无法直通）</span>
            <span>${dtsItems.length} 项</span>
          </div>
          <div class="release-group is-muted">${dtsItems.map((r, i) => buildReleaseRowHtml(r, i, false, forcedCategory)).join('')}</div>
        </div>
      `;
    }
    container.innerHTML = html;

    $$('[data-goto-downloads]', container).forEach((b) => {
      b.addEventListener('click', () => {
        closeDialog($('#detail-dialog'));
        switchView('downloads');
      });
    });

    $$('[data-grab-idx]', container).forEach((btn) => {
      btn.addEventListener('click', async () => {
        const list = btn.dataset.grabGroup === 'dts' ? dtsItems : goodItems;
        const rel = list[Number(btn.dataset.grabIdx)];
        if (!rel) return;
        const cat = btn.dataset.grabCat;
        const url = rel.magnetUrl || rel.downloadUrl || '';
        btn.disabled = true;
        btn.textContent = releaseHasMagnet(rel) ? '唤醒 qB...' : '解析中...';
        try {
          const res = await api('/api/qb/grab', {
            method: 'POST',
            body: JSON.stringify({ url, title: rel.title, category: cat }),
          });
          state.grabbedGuids.add(rel.guid);
          toast(res.message || '已推送至 qBittorrent');
          if (onUpdated) onUpdated();
          else renderReleaseCards(container, items, forcedCategory);
          refreshStatus();
        } catch (e) {
          toast(e.message, 'err');
          btn.disabled = false;
          btn.textContent = '重试';
        }
      });
    });
  }

  function populateIndexerFilter(items) {
    const sel = $('#filter-indexer');
    if (!sel) return;
    const counts = new Map();
    items.forEach((r) => {
      const name = r.indexer || 'Prowlarr';
      counts.set(name, (counts.get(name) || 0) + 1);
    });
    const sorted = Array.from(counts.entries()).sort((a, b) => b[1] - a[1]);
    sel.innerHTML = `<option value="">全部索引站${items.length ? ` (${items.length})` : ''}</option>`
      + sorted.map(([name, cnt]) => `<option value="${esc(name)}">${esc(name)} (${cnt})</option>`).join('');
    state.directFilters.indexer = '';
    sel.value = '';
  }

  async function runDirectSearch(query) {
    const q = (query ?? $('#direct-search-input').value).trim();
    if (!q) return;
    $('#direct-search-input').value = q;
    const listEl = $('#direct-search-results');
    const metaEl = $('#direct-search-meta');
    listEl.innerHTML = `<div class="empty-box"><span class="spinner"></span>正在唤醒 Prowlarr 并检索「${esc(q)}」...</div>`;
    try {
      const items = await api(`/api/search?q=${encodeURIComponent(q)}&category=${state.directCat}`);
      state.directResults = items;
      populateIndexerFilter(items);
      applyDirectFilters();
      refreshStatus();
    } catch (e) {
      listEl.innerHTML = `<div class="empty-box">搜索失败：${esc(e.message)}</div>`;
      metaEl.textContent = '搜索出错';
    }
  }

  function applyDirectFilters() {
    const all = state.directResults || [];
    const f = state.directFilters;
    const filtered = all.filter((r) => {
      if (f.magnetOnly && !releaseHasMagnet(r)) return false;
      if (f.only4k && r.badges?.resolution !== '4K') return false;
      if (f.hideDts && !r.lgC5Good) return false;
      if (f.indexer && (r.indexer || 'Prowlarr') !== f.indexer) return false;
      return true;
    });
    const metaEl = $('#direct-search-meta');
    if (metaEl && all.length) {
      const magCount = all.filter(releaseHasMagnet).length;
      const torOnly = all.length - magCount;
      metaEl.textContent = `共 ${all.length} 项 (${magCount} 含磁力 / ${torOnly} 纯种子) · 显示 ${filtered.length} 项`;
    } else if (metaEl) {
      metaEl.textContent = '共返回 0 项';
    }
    renderReleaseCards($('#direct-search-results'), filtered, null, () => applyDirectFilters());
  }

  // ---------- Downloads Tab (Diffed In-Place DOM Updates, Zero Poll Flicker) ----------
  function taskCategoryLabel(cat) {
    if (cat === 'tv') return `剧集 → ${mediaDirFor(true)}`;
    if (cat === 'movies') return `电影 → ${mediaDirFor(false)}`;
    return cat || '默认';
  }

  function createQueueItemEl(t) {
    const el = document.createElement('article');
    el.className = 'queue-item';
    el.dataset.taskHash = t.hash;
    el.innerHTML = `
      <div class="queue-top">
        <div class="queue-name"></div>
        <div class="engine-btns">
          <button type="button" class="btn btn-sm btn-glass" data-qb-toggle></button>
          <button type="button" class="btn btn-sm btn-danger" data-qb-del>移除</button>
        </div>
      </div>
      <div class="queue-bar"><div class="queue-bar-fill" style="width:0%"></div></div>
      <div class="queue-foot">
        <span class="q-left"></span>
        <span class="q-right"></span>
      </div>
    `;

    $('[data-qb-toggle]', el).addEventListener('click', async (ev) => {
      const btn = ev.currentTarget;
      try {
        await api('/api/qb/pause', {
          method: 'POST',
          body: JSON.stringify({ hashes: t.hash, paused: btn.dataset.paused !== '1' }),
        });
        loadDownloads();
      } catch (e) {
        toast(e.message, 'err');
      }
    });

    $('[data-qb-del]', el).addEventListener('click', async () => {
      const deleteFiles = confirm('是否同时删除硬盘上已下载的文件？\n确定 = 删除文件；取消 = 仅移除任务。');
      try {
        await api('/api/qb/delete', {
          method: 'POST',
          body: JSON.stringify({ hash: t.hash, deleteFiles }),
        });
        toast('任务已移除');
        loadDownloads();
      } catch (e) {
        toast(e.message, 'err');
      }
    });

    patchQueueItemEl(el, t);
    return el;
  }

  function patchQueueItemEl(el, t) {
    const pct = Math.round((t.progress || 0) * 1000) / 10;
    $('.queue-name', el).textContent = t.name;
    const toggleBtn = $('[data-qb-toggle]', el);
    toggleBtn.dataset.paused = t.paused ? '1' : '0';
    toggleBtn.textContent = t.paused ? '继续' : '暂停';
    $('.queue-bar-fill', el).style.width = `${pct}%`;
    $('.q-left', el).innerHTML = `${pct.toFixed(1)}% · ${fmtBytes(t.sizeBytes)} · <span class="spec-badge">${esc(taskCategoryLabel(t.category))}</span>`;
    $('.q-right', el).textContent = `↓ ${fmtSpeed(t.dlspeedBps)} · ↑ ${fmtSpeed(t.upspeedBps)} · 剩余 ${fmtEta(t.etaSecs)} · ${t.state}`;
  }

  async function loadDownloads() {
    try {
      const snap = await api('/api/qb/snapshot');
      const badge = $('#nav-dl-badge');
      const activeCount = (snap.tasks || []).filter((t) => !t.paused && t.progress < 0.9999).length;
      badge.hidden = activeCount === 0;
      badge.textContent = String(activeCount);

      $('#stat-down').textContent = fmtSpeed(snap.downBps);
      $('#stat-up').textContent = fmtSpeed(snap.upBps);
      $('#stat-count').textContent = snap.online ? `${snap.tasks.length} 个任务` : '深度休眠 (0 MB)';

      const list = $('#downloads-list');
      if (!snap.online) {
        if (!$('#dl-wake-qb', list)) {
          list.innerHTML = `
            <div class="empty-box">
              qBittorrent 当前处于 <strong>深度休眠状态（0 MB 内存）</strong>，点片下载时将自动冷启。
              <button type="button" class="btn btn-sm btn-primary" id="dl-wake-qb" style="margin-left:10px">手动唤醒</button>
            </div>
          `;
          $('#dl-wake-qb', list)?.addEventListener('click', async () => {
            try {
              await api('/api/services/qbittorrent/start', { method: 'POST' });
              toast('正在唤醒 qBittorrent...');
              setTimeout(() => { loadDownloads(); refreshStatus(); }, 1800);
            } catch (e) {
              toast(e.message, 'err');
            }
          });
        }
        return;
      }

      if (!snap.tasks.length) {
        list.innerHTML = `<div class="empty-box">下载队列为空（闲置达阈值后将自动休眠归零）。</div>`;
        return;
      }

      // Remove empty-box if transitioning from offline/empty to active tasks
      if ($('.empty-box', list)) list.innerHTML = '';

      const existing = new Map();
      $$('[data-task-hash]', list).forEach((node) => existing.set(node.dataset.taskHash, node));
      const seen = new Set();

      snap.tasks.forEach((t, idx) => {
        seen.add(t.hash);
        let node = existing.get(t.hash);
        if (node) {
          patchQueueItemEl(node, t);
        } else {
          node = createQueueItemEl(t);
        }
        if (list.children[idx] !== node) {
          list.insertBefore(node, list.children[idx] || null);
        }
      });

      existing.forEach((node, hash) => {
        if (!seen.has(hash)) node.remove();
      });
    } catch (e) {
      console.warn('qb snapshot failed:', e);
    }
  }

  function startDownloadPoll() {
    stopDownloadPoll();
    state.dlTimer = setInterval(() => {
      if (!document.hidden && state.view === 'downloads') loadDownloads();
    }, 2200);
  }
  function stopDownloadPoll() {
    if (state.dlTimer) { clearInterval(state.dlTimer); state.dlTimer = null; }
  }

  // ---------- Settings Dialog ----------
  function openSettingsDialog() {
    closeSidebar(true);
    const snap = state.status;
    if (snap) {
      $('#set-install-dir').value = snap.installDir || 'D:\\LightingArrs';
      $('#set-movies-dir').value = snap.moviesDir || '';
      $('#set-tv-dir').value = snap.tvDir || '';
      $('#set-idle-mins').value = String(snap.idleSleepMins ?? 15);
      $('#set-upload-limit').value = String(snap.uploadLimitKB ?? snap.uploadLimitKb ?? 500);
      $('#set-autostart').checked = !!snap.autostartEnabled;
      $('#set-tmdb-status').textContent = snap.hasTmdbKey
        ? '✓ 已配置 TMDB Key（留空保留现有 Key；输入 __CLEAR__ 可清除）'
        : '尚未配置 TMDB Key（填入后立即解锁 4K 影院海报墙）';
    }
    $('#set-tmdb-key').value = '';
    $('#settings-dialog').showModal();
  }

  async function saveSettings(ev) {
    ev.preventDefault();
    const btn = $('#settings-save-btn');
    btn.disabled = true;
    try {
      await api('/api/settings', {
        method: 'POST',
        body: JSON.stringify({
          installDir: $('#set-install-dir').value.trim(),
          moviesDir: $('#set-movies-dir').value.trim(),
          tvDir: $('#set-tv-dir').value.trim(),
          tmdbApiKey: $('#set-tmdb-key').value.trim(),
          idleSleepMins: Number($('#set-idle-mins').value) || 0,
          uploadLimitKB: Math.max(0, Number($('#set-upload-limit').value) || 0),
        }),
      });
      await api('/api/autostart', {
        method: 'POST',
        body: JSON.stringify({ enabled: $('#set-autostart').checked }),
      });
      toast('设置已保存，并已同步 qBittorrent 分类目录与上传限速');
      await closeDialog($('#settings-dialog'));
      await refreshStatus();
      loadHome();
    } catch (e) {
      toast(e.message, 'err');
    } finally {
      btn.disabled = false;
    }
  }

  // ---------- Boot ----------
  function boot() {
    syncNavTrigger('discover');
    wireDialog($('#detail-dialog'));
    wireDialog($('#settings-dialog'));
    wireDialog($('#spotlight-dialog'));
    wireSpotlightBrandChips();

    // Floating sidebar interactions
    $('#nav-trigger').addEventListener('click', () => openSidebar(true));
    $('#edge-hotzone').addEventListener('pointerenter', () => openSidebar(false));
    $('#glass-sidebar').addEventListener('pointerenter', () => clearTimeout(state.sidebarCloseTimer));
    $('#glass-sidebar').addEventListener('pointerleave', () => {
      if (!state.sidebarPinned) closeSidebar(false);
    });
    $('#sidebar-collapse-btn').addEventListener('click', () => closeSidebar(true));
    $('#sidebar-scrim').addEventListener('click', () => closeSidebar(true));

    // Sidebar navigation
    $$('.side-item[data-view]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (btn.dataset.view === 'discover') clearBrandOrSearchSection();
        switchView(btn.dataset.view);
      });
    });
    $$('.side-brand').forEach((btn) => {
      btn.addEventListener('click', () => loadBrandView(btn.dataset.brand));
    });
    $('#side-search-btn').addEventListener('click', openSpotlight);
    $('#side-shuffle-btn').addEventListener('click', () => {
      state.artSeed += 1;
      closeSidebar(true);
      if (state.home?.configured) {
        paintHero(state.home.hero[state.heroIdx], true);
        renderDiscoverShelves(state.home);
        toast('已轮换一批官方剧照');
      }
    });

    $('#open-spotlight-btn').addEventListener('click', openSpotlight);
    $('#engine-status-chip').addEventListener('click', () => switchView('engines'));
    $('#open-settings-btn').addEventListener('click', openSettingsDialog);
    $('#banner-open-settings').addEventListener('click', openSettingsDialog);
    $('#banner-open-engines').addEventListener('click', () => switchView('engines'));
    $('#clear-brand-section').addEventListener('click', clearBrandOrSearchSection);
    $('#hero-pause-btn').addEventListener('click', toggleHeroPause);

    // Spotlight search input, keyboard arrows & submit
    $('#spotlight-input').addEventListener('input', (ev) => {
      clearTimeout(state.spotlightTimer);
      const val = ev.target.value;
      state.spotlightTimer = setTimeout(() => runSpotlightQuery(val), 260);
    });
    $('#spotlight-input').addEventListener('keydown', (ev) => {
      if (ev.key === 'ArrowDown') {
        ev.preventDefault();
        highlightSpotlightRow(state.spotlightIdx + 1);
      } else if (ev.key === 'ArrowUp') {
        ev.preventDefault();
        highlightSpotlightRow(state.spotlightIdx - 1);
      }
    });
    $('#spotlight-form').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const rows = $$('.sp-row', $('#spotlight-results'));
      if (state.spotlightIdx >= 0 && rows[state.spotlightIdx]) {
        rows[state.spotlightIdx].click();
        return;
      }
      const q = $('#spotlight-input').value.trim();
      if (!q) return;
      if (!state.status?.hasTmdbKey) {
        await closeDialog($('#spotlight-dialog'));
        switchView('search');
        runDirectSearch(q);
      } else {
        runSpotlightQuery(q);
      }
    });
    $('#spotlight-direct-btn').addEventListener('click', async () => {
      const q = $('#spotlight-input').value.trim();
      await closeDialog($('#spotlight-dialog'));
      switchView('search');
      if (q) runDirectSearch(q);
      else $('#direct-search-input').focus();
    });

    // Global keyboard shortcuts
    document.addEventListener('keydown', (ev) => {
      if (ev.key === 'Escape' && document.body.classList.contains('sidebar-open')) {
        closeSidebar(true);
      }
      if ((ev.key === '/' || ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'k'))
        && !['INPUT', 'TEXTAREA'].includes(document.activeElement?.tagName)) {
        ev.preventDefault();
        openSpotlight();
      }
    });

    // Dialog close controls
    $('#detail-close-btn').addEventListener('click', () => closeDialog($('#detail-dialog')));
    $('#settings-close-btn').addEventListener('click', () => closeDialog($('#settings-dialog')));
    $('#settings-cancel-btn').addEventListener('click', () => closeDialog($('#settings-dialog')));
    $('#settings-form').addEventListener('submit', saveSettings);

    // Direct search controls with liquid sliding chip pill
    $('#direct-search-form').addEventListener('submit', (ev) => { ev.preventDefault(); runDirectSearch(); });
    const catGroup = $('#search-cat-group');
    $$('.chip', catGroup).forEach((chip) => {
      chip.addEventListener('click', () => {
        $$('.chip', catGroup).forEach((c) => c.classList.remove('active'));
        chip.classList.add('active');
        syncSlidingPill(catGroup, chip);
        state.directCat = chip.dataset.cat;
        if ($('#direct-search-input').value.trim()) runDirectSearch();
      });
    });
    const wireFilterPill = (selector, key) => {
      const btn = $(selector);
      if (!btn) return;
      btn.addEventListener('click', () => {
        state.directFilters[key] = !state.directFilters[key];
        btn.dataset.on = String(state.directFilters[key]);
        applyDirectFilters();
      });
    };
    wireFilterPill('#filter-magnet-only', 'magnetOnly');
    wireFilterPill('#filter-4k-only', 'only4k');
    wireFilterPill('#filter-c5-only', 'hideDts');
    $('#filter-indexer').addEventListener('change', (ev) => {
      state.directFilters.indexer = ev.target.value;
      applyDirectFilters();
    });

    // Download controls
    $('#dl-refresh-btn').addEventListener('click', loadDownloads);
    $('#dl-pause-all-btn').addEventListener('click', async () => {
      try {
        await api('/api/qb/pause', { method: 'POST', body: JSON.stringify({ hashes: 'all', paused: true }) });
        toast('已暂停全部任务');
        loadDownloads();
      } catch (e) {
        toast(e.message, 'err');
      }
    });
    $('#dl-resume-all-btn').addEventListener('click', async () => {
      try {
        await api('/api/qb/pause', { method: 'POST', body: JSON.stringify({ hashes: 'all', paused: false }) });
        toast('已恢复全部任务');
        loadDownloads();
      } catch (e) {
        toast(e.message, 'err');
      }
    });

    // Engine, Bootstrapper, NIC & SSE Log controls
    $('#eng-start-all').addEventListener('click', async () => {
      try {
        await api('/api/services/all/start', { method: 'POST' });
        toast('正在唤醒全部引擎...');
        setTimeout(refreshStatus, 1000);
      } catch (e) {
        toast(e.message, 'err');
      }
    });
    $('#eng-stop-all').addEventListener('click', async () => {
      try {
        await api('/api/services/all/stop', { method: 'POST' });
        toast('已下发全部引擎优雅休眠');
        setTimeout(refreshStatus, 1000);
      } catch (e) {
        toast(e.message, 'err');
      }
    });
    $('#bootstrap-install-btn').addEventListener('click', startBootstrapInstall);
    $('#nic-refresh-btn').addEventListener('click', loadNetworkAdapters);
    $('#nic-bind-recommended-btn').addEventListener('click', () => bindQbNic(null));
    $$('[data-log]').forEach((b) => b.addEventListener('click', () => connectLogStream(b.dataset.log)));
    $('#clear-logs-btn').addEventListener('click', clearLogs);
    $('#refresh-logs-btn').addEventListener('click', () => loadLogs(state.activeLogService));

    window.addEventListener('resize', () => {
      syncSidebarPill();
      syncSlidingPill($('#search-cat-group'), $('#search-cat-group .chip.active'));
      syncSlidingPill($('#log-tabs-group'), $('#log-tabs-group .chip.active'));
    }, { passive: true });

    refreshStatus();
    loadHome();
    setInterval(() => { if (!document.hidden) refreshStatus(); }, 10000);
  }

  boot();
})();
