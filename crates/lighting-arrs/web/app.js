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
      speedSort: true,
      magnetOnly: false,
      only4k: false,
      hideDts: false,
      indexer: '',
    },
    detailResults: [],
    detailTargetCat: 'movies',
    detailFilters: {
      speedSort: true,
      magnetOnly: false,
      hideDts: false,
    },
    probeCache: new Map(),
    probeSeq: 0,
    probeLoading: false,
    probeStatusText: '',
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
    detailSourceCard: null,
    detailSourceMode: 'landscape',
    dlHistory: [],
    dlEvents: [],
    dlPeakBps: 0,
    dlPrevOnline: null,
    dlPrevCompleted: new Set(),
    healthOpen: false,
    expandedTaskHash: null,
    drawerTab: 'peers',
    drawerDetails: new Map(),
    drawerDirtyFiles: new Map(),
    lastDiskSummary: null,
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
    // Compute layout coordinates via offsetParent chain (immune to CSS transform: scale()
    // during sidebar slide-in or button :active press!).
    let x = 0;
    let y = 0;
    let node = activeEl;
    let reached = false;
    while (node && node !== container) {
      x += node.offsetLeft || 0;
      y += node.offsetTop || 0;
      node = node.offsetParent;
      if (node === container) {
        reached = true;
        break;
      }
    }
    const w = activeEl.offsetWidth;
    const h = activeEl.offsetHeight;
    if (w === 0 || h === 0) return;
    if (!reached) {
      const cRect = container.getBoundingClientRect();
      const aRect = activeEl.getBoundingClientRect();
      x = aRect.left - cRect.left + container.scrollLeft;
      y = aRect.top - cRect.top + container.scrollTop;
    }

    pill.style.width = `${w}px`;
    pill.style.height = `${h}px`;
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
    if (!dialog.open || dialog.hasAttribute('data-vt-closing')) return;

    // Bidirectional shared-element View Transition when closing Cinema Detail back to its source card!
    if (
      dialog.id === 'detail-dialog'
      && document.startViewTransition
      && !REDUCED_MOTION.matches
    ) {
      const sourceCard = state.detailSourceCard;
      const canMorphBack = sourceCard
        && sourceCard.isConnected
        && sourceCard.getBoundingClientRect().width > 0
        && $('[data-vt-poster="true"]', dialog);

      if (canMorphBack) {
        dialog.setAttribute('data-vt-closing', '');
        document.documentElement.classList.add('vt-morphing-detail');
        $$('.tv-card.vt-active').forEach((el) => el.classList.remove('vt-active'));
        try {
          const vt = document.startViewTransition(() => {
            dialog.close();
            sourceCard.classList.add('vt-active');
          });
          await vt.finished;
        } catch (_) {
          if (dialog.open) dialog.close();
        } finally {
          sourceCard.classList.remove('vt-active');
          document.documentElement.classList.remove('vt-morphing-detail');
          dialog.removeAttribute('data-vt-closing');
          state.detailSourceCard = null;
        }
        return;
      }
      state.detailSourceCard = null;
    }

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
    // Always intercept backdrop clicks so reverse View Transition triggers cleanly even when
    // native `closedby="any"` light-dismiss is supported.
    dialog.addEventListener('click', (ev) => {
      if (ev.target !== dialog) return;
      const r = dialog.getBoundingClientRect();
      const inside = r.top <= ev.clientY && ev.clientY <= r.top + r.height
        && r.left <= ev.clientX && ev.clientX <= r.left + r.width;
      if (!inside) {
        ev.preventDefault();
        closeDialog(dialog);
      }
    });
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
      const isEmbedded = (snap.downloadEngine || 'qbittorrent') === 'embeddedRqbit';
      const missingEngine = !snap.prowlarrInstalled || (!isEmbedded && !snap.qbInstalled);
      $('#banner-open-engines').hidden = !missingEngine;
      const dlTab = $('#log-tab-dl');
      if (dlTab) dlTab.textContent = isEmbedded ? '内置引擎日志' : 'qBittorrent 日志';
      const dlEyebrow = $('#dl-eyebrow');
      if (dlEyebrow) {
        dlEyebrow.textContent = isEmbedded
          ? 'EMBEDDED RQBIT · DIRECT TO MEDIA LIBRARY'
          : 'QBITTORRENT · DIRECT TO MEDIA LIBRARY';
      }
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
    const isEmbedded = (snap.downloadEngine || 'embeddedRqbit') === 'embeddedRqbit';
    const missing = isEmbedded
      ? !snap.prowlarrInstalled
      : (!snap.prowlarrInstalled || !snap.qbInstalled || !snap.qbIniReady);
    card.hidden = !missing && $('#bootstrap-progress').hidden;
    if (snap.installDir && !$('#bootstrap-dir-input').value) {
      $('#bootstrap-dir-input').value = snap.installDir;
    }
    const titleEl = $('#bootstrap-title');
    const subEl = $('#bootstrap-sub');
    if (titleEl) {
      titleEl.textContent = isEmbedded
        ? '一键部署便携版 Prowlarr（内置 BT 引擎已就绪）'
        : '一键部署便携版 Prowlarr & qBittorrent';
    }
    if (subEl) {
      subEl.textContent = isEmbedded
        ? '当前采用内置轻量 BT 引擎（librqbit，零外部进程），一键部署仅拉取 Prowlarr 并自动配置物理网卡。'
        : '自动拉取官方便携包、零污染解包并渲染 Posix IO + 防 PCDN 限速配置。';
    }
    const pills = $('#bootstrap-pills');
    const items = isEmbedded
      ? [
          { label: 'Prowlarr', ok: snap.prowlarrInstalled },
          { label: '内置 BT 引擎', ok: true },
        ]
      : [
          { label: 'Prowlarr', ok: snap.prowlarrInstalled },
          { label: 'qBittorrent', ok: snap.qbInstalled },
          { label: 'qB 便携配置', ok: snap.qbIniReady },
        ];
    pills.innerHTML = items
      .map((p) => `<span class="spec-badge ${p.ok ? 'truehd' : ''}">${p.ok ? '✓' : '○'} ${p.label}</span>`)
      .join('');
  }

  async function startBootstrapInstall() {
    const btn = $('#bootstrap-install-btn');
    const dir = $('#bootstrap-dir-input').value.trim();
    const isEmbedded = (state.status?.downloadEngine || 'embeddedRqbit') === 'embeddedRqbit';
    btn.disabled = true;
    try {
      await api('/api/bootstrap/install', {
        method: 'POST',
        body: JSON.stringify({ installDir: dir || null, prowlarr: true, qbittorrent: !isEmbedded }),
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
    const isEmbedded = (snap.downloadEngine || 'embeddedRqbit') === 'embeddedRqbit';
    const descMap = {
      prowlarr: '蓝光与整季剧集聚合索引器 · 搜索时按需冷启 · 闲置自动休眠',
      qbittorrent: isEmbedded
        ? '内置纯 Rust BT 引擎（librqbit · 零外部进程）· 物理网卡硬绑 · 完成自动停种并原子入库'
        : '隐藏便携 BT 下载内核 · 物理网卡直连 · 防 PCDN 自动停种',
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
      const isEmbeddedCard = isEmbedded && s.id === 'qbittorrent';
      return `
        <article class="engine-card glass-plate ${beamCls}">
          <div class="engine-top">
            <div class="engine-name"><span class="dot ${dotCls}"></span><span>${esc(s.name)}</span></div>
            <span class="spec-badge ${badgeCls}">${stateLabel}</span>
          </div>
          <div style="font-size:13px;color:var(--text-muted)">${descMap[s.id] || ''}</div>
          <div class="engine-meta">
            ${isEmbeddedCard
              ? `<span>模式 <strong>内置零进程</strong></span>
                 <span>绑定网卡 <strong>${esc(snap.qbBoundNic || '自动推荐')}</strong></span>`
              : `<span>端口 <strong>:${s.port}</strong></span>
                 <span>PID <strong>${s.pid ?? '—'}</strong></span>`}
            <span>自动休眠 <strong>${snap.idleSleepMins > 0 ? `${snap.idleSleepMins} 分钟` : '已关闭'}</strong></span>
          </div>
          <div class="engine-btns">
            ${isUp
              ? `<button type="button" class="btn btn-sm btn-glass" data-svc="${s.id}" data-act="sleep">立即休眠</button>
                 <button type="button" class="btn btn-sm btn-ghost" data-svc="${s.id}" data-act="restart">重启</button>`
              : `<button type="button" class="btn btn-sm btn-primary" data-svc="${s.id}" data-act="start">唤醒引擎</button>`}
            ${isEmbeddedCard
              ? `<button type="button" class="btn btn-sm btn-ghost" data-goto-downloads>查看下载队列 →</button>`
              : `<button type="button" class="btn btn-sm btn-ghost" data-open-webui="${s.id}" data-webui-url="${esc(s.webuiUrl)}" data-running="${kind === 'running' ? '1' : '0'}">
                   ${kind === 'running' ? '打开原版 WebUI ↗' : '唤醒并打开 WebUI ↗'}
                 </button>`}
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

    $$('[data-goto-downloads]', cards).forEach((btn) => {
      btn.addEventListener('click', () => switchView('downloads'));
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

  function pickBackdropPath(card) {
    if (!card) return '';
    const pool = [];
    if (card.backdropPath) pool.push(card.backdropPath);
    if (Array.isArray(card.extraBackdrops)) {
      card.extraBackdrops.forEach((p) => { if (!pool.includes(p)) pool.push(p); });
    }
    if (!pool.length) return '';
    const idx = (state.artSeed + ((card.id || 0) % 7)) % pool.length;
    return pool[idx];
  }

  function pickBackdrop(card, size = 'w780') {
    const path = pickBackdropPath(card);
    return path ? `${TMDB_IMG}/${size}${path}` : '';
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

    const heroBgPath = pickBackdropPath(item);
    $('#hero-find-btn').onclick = () => openTitleDetail(item.kind, item.id, true, { sourceMode: 'landscape', lockedBackdropPath: heroBgPath });
    $('#hero-detail-btn').onclick = () => openTitleDetail(item.kind, item.id, false, { sourceMode: 'landscape', lockedBackdropPath: heroBgPath });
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
    const pickedBgPath = isPortrait ? '' : pickBackdropPath(card);
    const artUrl = isPortrait
      ? (card.posterPath ? `${TMDB_IMG}/w342${card.posterPath}` : '')
      : (pickedBgPath ? `${TMDB_IMG}/w780${pickedBgPath}` : (card.posterPath ? `${TMDB_IMG}/w500${card.posterPath}` : ''));

    const subParts = [];
    if (card.year) subParts.push(card.year);
    if (card.rating > 0) subParts.push(`★ ${card.rating.toFixed(1)}`);
    if (!subParts.length) subParts.push(card.kind === 'tv' ? '剧集' : card.kind === 'person' ? '影人' : '电影');

    return `
      <button type="button" class="tv-card ${isPortrait ? 'portrait' : ''}" style="--ci:${idx}" data-kind="${esc(card.kind)}" data-id="${card.id}" data-mode="${isPortrait ? 'portrait' : 'landscape'}" data-bg-path="${esc(pickedBgPath)}">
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
        const sourceMode = cardEl.dataset.mode || 'landscape';
        const lockedBackdropPath = cardEl.dataset.bgPath || '';
        if (kind === 'person') openPersonDetail(id);
        else openTitleDetail(kind, id, false, { sourceCard: cardEl, sourceMode, lockedBackdropPath });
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

  // ---------- Spotlight Search & Command Palette (with Keyboard ↑/↓ Navigation) ----------
  async function setQuickUploadCap(kb) {
    try {
      await api('/api/settings', {
        method: 'POST',
        body: JSON.stringify({ uploadLimitKB: kb }),
      });
      if (state.status) {
        state.status.uploadLimitKB = kb;
        state.status.uploadLimitKb = kb;
      }
      const capEl = $('#stat-up-cap');
      if (capEl) capEl.textContent = kb > 0 ? String(kb) : '不限';
      toast(kb > 0 ? `上行防 PCDN 限速已切换至 ${kb} KB/s（热生效）` : '已解除全局上行限速（热生效）');
      loadDownloads();
      refreshStatus();
    } catch (e) {
      toast(e.message, 'err');
    }
  }

  function buildSpotlightCommands() {
    return [
      {
        id: 'go-downloads',
        icon: '↓',
        title: '打开下载队列',
        meta: '查看实时速率脉冲、节点详情与磁盘余量',
        keys: '下载 队列 downloads queue 速度 进度',
        run: () => switchView('downloads'),
      },
      {
        id: 'pause-all',
        icon: '⏸',
        title: '暂停全部下载任务',
        meta: '立即暂停队列中所有活动种子',
        keys: '暂停 全部 pause stop',
        run: async () => {
          await api('/api/qb/pause', { method: 'POST', body: JSON.stringify({ hashes: 'all', paused: true }) });
          toast('已暂停全部任务');
          loadDownloads();
        },
      },
      {
        id: 'resume-all',
        icon: '▶',
        title: '继续全部下载任务',
        meta: '恢复队列中已暂停的下载任务',
        keys: '继续 恢复 全部 resume start',
        run: async () => {
          await api('/api/qb/pause', { method: 'POST', body: JSON.stringify({ hashes: 'all', paused: false }) });
          toast('已恢复全部任务');
          loadDownloads();
        },
      },
      {
        id: 'cap-200',
        icon: '⚡',
        title: '切换上传限速：200 KB/s（严防 PCDN）',
        meta: '即时热更新内置 BT 引擎上行上限',
        keys: '限速 200 200k pcdn 上传 limit',
        run: () => setQuickUploadCap(200),
      },
      {
        id: 'cap-500',
        icon: '⚡',
        title: '切换上传限速：500 KB/s（推荐默认）',
        meta: '平衡下载握手速率与防 PCDN 保护',
        keys: '限速 500 500k pcdn 上传 limit',
        run: () => setQuickUploadCap(500),
      },
      {
        id: 'cap-1024',
        icon: '⚡',
        title: '切换上传限速：1 MB/s（1024 KB/s）',
        meta: '适合高活跃热门 4K 原盘加速抢种',
        keys: '限速 1m 1024 上传 limit',
        run: () => setQuickUploadCap(1024),
      },
      {
        id: 'sleep-all',
        icon: '☾',
        title: '全部引擎优雅休眠（0 MB 待机）',
        meta: '休眠 Prowlarr 与 BT 引擎释放全部内存',
        keys: '休眠 sleep 释放 内存 停止',
        run: async () => {
          await api('/api/services/all/stop', { method: 'POST' });
          toast('已下发全部引擎优雅休眠');
          setTimeout(() => { refreshStatus(); loadDownloads(); }, 900);
        },
      },
      {
        id: 'wake-dl',
        icon: '⚡',
        title: '唤醒内置 BT 下载引擎',
        meta: '冷启物理网卡直连与 MSE/PE 加密会话',
        keys: '唤醒 wake 启动 引擎 rqbit',
        run: async () => {
          await api('/api/services/qbittorrent/start', { method: 'POST' });
          toast('正在唤醒内置 BT 引擎...');
          switchView('downloads');
          setTimeout(() => { refreshStatus(); loadDownloads(); }, 1500);
        },
      },
      {
        id: 'go-engines',
        icon: '⚙',
        title: '引擎状态与物理网卡绑定',
        meta: '查看 TUN 泄漏防护、网卡绑定与实时日志',
        keys: '网卡 nic tun 引擎 日志 engines',
        run: () => switchView('engines'),
      },
      {
        id: 'open-settings',
        icon: '⌘',
        title: '打开控制台与影库目录设置',
        meta: '查看磁盘余量、修改电影/剧集入库路径与 Jellyfin Key',
        keys: '设置 settings 目录 磁盘 jellyfin tmdb',
        run: () => openSettingsDialog(),
      },
    ];
  }

  function matchSpotlightCommands(rawQuery) {
    const isExplicitCmd = rawQuery.startsWith('>') || rawQuery.startsWith('》');
    const clean = rawQuery.replace(/^[>》]\s*/, '').trim().toLowerCase();
    const cmds = buildSpotlightCommands();
    if (isExplicitCmd) {
      if (!clean) return cmds;
      return cmds.filter((c) => `${c.title} ${c.meta} ${c.keys}`.toLowerCase().includes(clean));
    }
    if (!clean) return [];
    return cmds.filter((c) => c.keys.toLowerCase().split(/\s+/).some((k) => k.length >= 2 && clean.includes(k))
      || c.title.toLowerCase().includes(clean)).slice(0, 3);
  }

  function renderSpotlightCmdRows(cmds) {
    return cmds.map((c) => `
      <button type="button" class="sp-row" data-sp-cmd="${esc(c.id)}">
        <div class="sp-cmd-icon">${esc(c.icon)}</div>
        <div>
          <div class="sp-title">${esc(c.title)}</div>
          <div class="sp-meta">${esc(c.meta)}</div>
        </div>
      </button>
    `).join('');
  }

  function wireSpotlightCmdRows(box) {
    const cmds = buildSpotlightCommands();
    $$('[data-sp-cmd]', box).forEach((row) => {
      row.addEventListener('click', async () => {
        const cmd = cmds.find((c) => c.id === row.dataset.spCmd);
        await closeDialog($('#spotlight-dialog'));
        if (cmd) {
          try {
            await cmd.run();
          } catch (e) {
            toast(e.message, 'err');
          }
        }
      });
    });
  }

  function openSpotlight() {
    closeSidebar(true);
    state.spotlightIdx = -1;
    const dlg = $('#spotlight-dialog');
    if (!dlg.open) dlg.showModal();
    const inp = $('#spotlight-input');
    inp.focus();
    inp.select();
    if (!inp.value.trim()) runSpotlightQuery('');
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
        <div class="spotlight-hints">
          <span class="hint-label">引擎指令（输入 &gt;）：</span>
          <button type="button" class="chip" data-sp-cmd="go-downloads">下载队列</button>
          <button type="button" class="chip" data-sp-cmd="pause-all">暂停全部</button>
          <button type="button" class="chip" data-sp-cmd="cap-200">限速 200K</button>
          <button type="button" class="chip" data-sp-cmd="sleep-all">全部休眠</button>
        </div>
      `;
      wireSpotlightBrandChips();
      wireSpotlightCmdRows(box);
      return;
    }

    const isExplicitCmd = trimmed.startsWith('>') || trimmed.startsWith('》');
    const matchedCmds = matchSpotlightCommands(trimmed);
    if (isExplicitCmd) {
      if (!matchedCmds.length) {
        box.innerHTML = `<div style="padding:14px 4px;color:var(--text-muted);font-size:13px">未找到匹配指令，试试输入「&gt; 暂停」「&gt; 限速」「&gt; 休眠」「&gt; 网卡」。</div>`;
        return;
      }
      box.innerHTML = `<div class="sp-section-sep">引擎快捷指令</div><div class="spotlight-list">${renderSpotlightCmdRows(matchedCmds)}</div>`;
      wireSpotlightCmdRows(box);
      highlightSpotlightRow(0);
      return;
    }

    if (!state.status?.hasTmdbKey) {
      const cmdHtml = matchedCmds.length
        ? `<div class="sp-section-sep">引擎快捷指令</div><div class="spotlight-list">${renderSpotlightCmdRows(matchedCmds)}</div>`
        : '';
      box.innerHTML = `${cmdHtml}<div style="font-size:13px;color:var(--text-muted);padding:8px 0">未配置 TMDB Key，按回车将直接用 Prowlarr 搜索「${esc(trimmed)}」。</div>`;
      wireSpotlightCmdRows(box);
      return;
    }

    box.innerHTML = `${matchedCmds.length ? `<div class="sp-section-sep">引擎快捷指令</div><div class="spotlight-list">${renderSpotlightCmdRows(matchedCmds)}</div>` : ''}<div style="padding:14px 4px;color:var(--text-muted);font-size:13px"><span class="spinner"></span>正在检索「${esc(trimmed)}」...</div>`;
    wireSpotlightCmdRows(box);
    try {
      const items = await api(`/api/tmdb/search?q=${encodeURIComponent(trimmed)}`);
      indexCards(items);
      const cmdSection = matchedCmds.length
        ? `<div class="sp-section-sep">引擎快捷指令</div><div class="spotlight-list">${renderSpotlightCmdRows(matchedCmds)}</div>`
        : '';
      if (!items.length) {
        box.innerHTML = `${cmdSection}<div style="padding:14px 4px;color:var(--text-muted);font-size:13px">TMDB 无匹配结果，可点右侧「直搜种子」用 Prowlarr 检索。</div>`;
        wireSpotlightCmdRows(box);
        return;
      }
      box.innerHTML = `${cmdSection}${matchedCmds.length ? '<div class="sp-section-sep">影片与影人</div>' : ''}<div class="spotlight-list">${items.slice(0, 8).map((c) => {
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
      wireSpotlightCmdRows(box);

      $$('.sp-row[data-sp-kind]', box).forEach((row) => {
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
  function buildDetailShellHtml(d, isLoadingExtra, opts = {}) {
    const sourceMode = opts.sourceMode || 'landscape';
    const isPortraitSource = sourceMode === 'portrait';
    const activeBgPath = opts.lockedBackdropPath || pickBackdropPath(d) || d.backdropPath || '';
    const backdrop = activeBgPath ? `${TMDB_IMG}/w1280${activeBgPath}` : '';
    const poster = d.posterPath ? `${TMDB_IMG}/w342${d.posterPath}` : '';
    const showSidePoster = isPortraitSource && !!poster;
    const heroVtAttr = !showSidePoster ? 'data-vt-poster="true"' : '';
    const posterVtAttr = showSidePoster ? 'data-vt-poster="true"' : '';
    const isTv = d.kind === 'tv';
    const defaultQuery = isTv
      ? `${d.originalTitle || d.title} S01`
      : `${d.originalTitle || d.title} ${d.year || ''}`.trim();

    return `
      <div class="detail-hero" id="detail-hero-el" ${heroVtAttr} data-has-bg="${backdrop ? '1' : '0'}" style="${backdrop ? `background-image:url(${backdrop})` : ''}">
        <div class="detail-hero-scrim"></div>
        <div class="detail-hero-inner">
          ${showSidePoster ? `<img class="detail-poster" ${posterVtAttr} src="${poster}" alt="${esc(d.title)}" />` : ''}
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
            <span>4K 蓝光片源（画质 · 国内火种优先）</span>
            <span style="font-size:12px;font-weight:400;color:var(--text-muted)">直落：${esc(mediaDirFor(isTv))}</span>
          </div>
          <div id="detail-seasons-slot"></div>
          <form class="detail-search-bar" id="detail-search-form">
            <input type="search" id="detail-search-input" class="field-input" value="${esc(defaultQuery)}" />
            <button type="submit" class="btn btn-primary btn-sm">搜索 4K 蓝光</button>
          </form>
          <div class="detail-filter-row" id="detail-filter-row" hidden>
            <div class="filter-pills-row">
              <button type="button" class="filter-pill" id="detail-filter-speed" data-on="${String(state.detailFilters.speedSort)}">国内火种优先</button>
              <button type="button" class="filter-pill" id="detail-filter-magnet" data-on="false">仅磁力</button>
              <button type="button" class="filter-pill" id="detail-filter-dts" data-on="false">隐藏纯 DTS</button>
            </div>
            <span class="subbar-hint" id="detail-search-meta"></span>
          </div>
          <div id="detail-releases" class="release-list">
            <div class="empty-box">点击「搜索 4K 蓝光」自动检索 4K 片源并按国内火种优先排序。</div>
          </div>
        </div>
      </div>
    `;
  }

  async function openTitleDetail(kind, id, autoSearch = false, opts = {}) {
    const dialog = $('#detail-dialog');
    const body = $('#detail-body');
    const cached = state.cardIndex.get(`${kind}:${id}`);
    const sourceMode = opts.sourceMode || (cached?.backdropPath ? 'landscape' : 'portrait');
    const lockedBackdropPath = opts.lockedBackdropPath || pickBackdropPath(cached);
    state.detailSourceCard = opts.sourceCard || null;
    state.detailSourceMode = sourceMode;

    const shellOpts = { sourceMode, lockedBackdropPath };

    // L1: Immediately hydrate with cached card so View Transition morphs active-poster seamlessly!
    // Remove .vt-active from source card INSIDE the transition callback so old snapshot has the card
    // and new snapshot has ONLY the detail target (never two simultaneous active-poster elements).
    const showModalNow = () => {
      $$('.tv-card.vt-active').forEach((el) => el.classList.remove('vt-active'));
      if (cached) {
        body.innerHTML = buildDetailShellHtml(cached, true, shellOpts);
      } else {
        body.innerHTML = `<div class="empty-box" style="margin:40px"><span class="spinner"></span>正在载入影片详情...</div>`;
      }
      if (!dialog.open) dialog.showModal();
    };

    if (!dialog.open) {
      document.documentElement.classList.add('vt-morphing-detail');
      runViewTransition(showModalNow, () => {
        document.documentElement.classList.remove('vt-morphing-detail');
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
        body.innerHTML = buildDetailShellHtml(d, false, shellOpts);
        $('#detail-title', body)?.focus({ preventScroll: true });
      } else {
        // Softly enrich already-mounted shell WITHOUT replacing the card's matched backdrop or poster!
        const heroEl = $('#detail-hero-el', body);
        if (heroEl && heroEl.dataset.hasBg !== '1' && d.backdropPath) {
          heroEl.style.backgroundImage = `url(${TMDB_IMG}/w1280${d.backdropPath})`;
          heroEl.dataset.hasBg = '1';
        }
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
          runDetailReleaseSearch($('#detail-search-input', body).value.trim(), isTv ? 'tv' : 'movies', true);
        };
      }
      state.detailResults = [];
      state.detailFilters = { speedSort: true, magnetOnly: false, hideDts: false };
      const detailSpeedBtn = $('#detail-filter-speed', body);
      const detailMagBtn = $('#detail-filter-magnet', body);
      const detailDtsBtn = $('#detail-filter-dts', body);
      if (detailSpeedBtn) {
        detailSpeedBtn.dataset.on = 'true';
        detailSpeedBtn.onclick = () => {
          state.detailFilters.speedSort = !state.detailFilters.speedSort;
          detailSpeedBtn.dataset.on = String(state.detailFilters.speedSort);
          applyDetailFilters();
        };
      }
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

  function isProwlarrRunning() {
    const svc = (state.status?.services || []).find((s) => s.id === 'prowlarr');
    return svc?.state?.kind === 'running';
  }

  function renderReleaseSkeleton(container, query) {
    if (!container) return;
    const statusMsg = isProwlarrRunning()
      ? `正在检索「${esc(query)}」并并发校验国内火种...`
      : `正在按需唤醒聚合引擎并检索「${esc(query)}」...`;
    const widths = ['wide', '', 'short', 'wide', ''];
    const rows = widths
      .map((w) => `
        <div class="release-skeleton-row" aria-hidden="true">
          <div class="sk-col">
            <div class="sk-bar sk-title ${w}"></div>
            <div class="sk-tags">
              <div class="sk-bar sk-pill lg"></div>
              <div class="sk-bar sk-pill sm"></div>
              <div class="sk-bar sk-pill"></div>
            </div>
          </div>
          <div class="sk-col" style="align-items:flex-end">
            <div class="sk-bar sk-metric"></div>
            <div class="sk-bar sk-metric" style="width:74px"></div>
          </div>
          <div class="sk-bar sk-btn"></div>
        </div>
      `)
      .join('');
    container.innerHTML = `
      <div class="release-skeleton-wrap">
        <div class="release-skeleton-status"><span class="spinner"></span><span>${statusMsg}</span></div>
        ${rows}
      </div>
    `;
  }

  function hydrateEmbeddedProbes(items, elapsedMs) {
    let aliveCount = 0;
    let probedCount = 0;
    let cnHits = 0;
    for (const r of items || []) {
      const h = releaseProbeHash(r);
      if (h && r.probe) {
        state.probeCache.set(h, r.probe);
      }
      const p = (h && state.probeCache.get(h)) || r.probe;
      if (p && p.trackersResponded > 0) {
        probedCount += 1;
        if ((p.liveSeeders || 0) > 0) aliveCount += 1;
        if ((p.cnIpv6Peers || 0) > 0) cnHits += 1;
      }
    }
    const secStr = elapsedMs < 120 ? '缓存秒出' : `${(elapsedMs / 1000).toFixed(1)}s`;
    if (probedCount > 0) {
      state.probeStatusText = cnHits > 0
        ? `已验活 ${aliveCount}/${probedCount} · 含 ${cnHits} 项国内IPv6 (${secStr})`
        : `已验活 ${aliveCount}/${probedCount} (${secStr})`;
    } else {
      state.probeStatusText = secStr;
    }
  }

  async function runDetailReleaseSearch(query, targetCategory, forceRefresh = false) {
    const listEl = $('#detail-releases');
    const filterRow = $('#detail-filter-row');
    if (!query) return;
    state.detailTargetCat = targetCategory;
    if (filterRow) filterRow.hidden = true;
    renderReleaseSkeleton(listEl, query);
    const t0 = performance.now();
    try {
      const catParam = targetCategory === 'tv' ? 'all' : 'movie';
      const refreshParam = forceRefresh ? '&refresh=1' : '';
      const items = await api(`/api/search?q=${encodeURIComponent(query)}&category=${catParam}${refreshParam}`);
      state.detailResults = items;
      hydrateEmbeddedProbes(items, performance.now() - t0);
      if (filterRow) filterRow.hidden = items.length === 0;
      applyDetailFilters(true);
      refreshStatus();
    } catch (e) {
      listEl.innerHTML = `<div class="empty-box">搜索失败：${esc(e.message)}</div>`;
    }
  }

  function applyDetailFilters(animateIn = false) {
    const listEl = $('#detail-releases');
    if (!listEl) return;
    const all = state.detailResults || [];
    const filtered = sortReleasesPlan2(
      all.filter((r) => {
        if (state.detailFilters.magnetOnly && !releaseHasMagnet(r)) return false;
        if (state.detailFilters.hideDts && r.badges?.pureDts) return false;
        return true;
      }),
      state.detailFilters.speedSort
    );
    const metaEl = $('#detail-search-meta');
    if (metaEl) {
      const magCount = all.filter(releaseHasMagnet).length;
      const torOnly = all.length - magCount;
      const probeHint = state.probeStatusText ? ` · ${state.probeStatusText}` : '';
      metaEl.textContent = `共 ${all.length} 项 (${magCount} 含磁力 / ${torOnly} 纯种子) · 显示 ${filtered.length} 项${probeHint}`;
    }
    renderReleaseCards(listEl, filtered, state.detailTargetCat, () => applyDetailFilters(false), animateIn);
  }

  // ---------- Pre-Download BEP 15 Live Scrape & CN IPv6 Peer Probe ----------
  function releaseProbeHash(r) {
    const h = (r?.infoHash || '').trim().toLowerCase();
    return /^[0-9a-f]{40}$/.test(h) ? h : '';
  }

  function releaseProbeFor(r) {
    const h = releaseProbeHash(r);
    return (h && state.probeCache.get(h)) || r?.probe || null;
  }

  function releasePlan2Key(r, prioritizeDomesticSpeed) {
    const b = r.badges || {};
    const p = releaseProbeFor(r);
    const isDead = p?.speedTier === 'dead' || (!p && (r.seeders || 0) === 0);
    const aliveTier = isDead ? 0 : b.russianDubOnly ? 1 : 2;
    const resRank = b.resolution === '4K' ? 3 : b.resolution === '1080P' ? 2 : b.resolution === '720P' ? 1 : 0;
    const cmcc = p?.cmccIpv6Peers || 0;
    const cn = p?.cnIpv6Peers || 0;
    const live = p && p.trackersResponded > 0 ? (p.liveSeeders || 0) : (r.seeders || 0);
    const cnSpeedTier = !prioritizeDomesticSpeed
      ? 0
      : cmcc >= 1
        ? 4
        : cn >= 1
          ? 3
          : p && p.liveSeeders >= 150
            ? 2
            : (p && p.liveSeeders >= 40) || (!p && (r.seeders || 0) >= 80)
              ? 1
              : 0;
    const cnPeerCount = prioritizeDomesticSpeed ? cmcc * 10 + cn : 0;
    const lower = (r.title || '').toLowerCase();
    const remuxRank = b.remux ? 2 : (lower.includes('uhd') || lower.includes('bluray') || lower.includes('blu-ray') || (r.sizeBytes || 0) >= 15e9) ? 1 : 0;
    const hdrRank = b.dolbyVision ? 2 : b.hdr ? 1 : 0;
    const audioRank = b.truehd ? 3 : (b.ddp || b.atmos) ? 2 : b.pureDts ? 0 : 1;
    return [aliveTier, resRank, cnSpeedTier, cnPeerCount, remuxRank, hdrRank, audioRank, live, b.multiIndexerCount || 0, r.sizeBytes || 0];
  }

  function sortReleasesPlan2(items, prioritizeDomesticSpeed) {
    return items.slice().sort((a, b) => {
      const ka = releasePlan2Key(a, prioritizeDomesticSpeed);
      const kb = releasePlan2Key(b, prioritizeDomesticSpeed);
      for (let i = 0; i < ka.length; i += 1) {
        if (kb[i] !== ka[i]) return kb[i] - ka[i];
      }
      return 0;
    });
  }

  async function probeSingleReleasePeers(hash, onReRender, btn) {
    if (!hash) return;
    if (btn) {
      btn.disabled = true;
      btn.textContent = '探测中...';
    }
    try {
      const resp = await api('/api/search/probe', {
        method: 'POST',
        body: JSON.stringify({ hashes: [hash], peerProbeHashes: [hash] }),
      });
      const hit = resp?.results?.[hash];
      if (hit) {
        state.probeCache.set(hash, hit);
        toast(hit.cnIpv6Peers > 0
          ? `探测完成：发现 ${hit.cnIpv6Peers} 个国内 IPv6 节点（实时 ${hit.liveSeeders} 活种）`
          : `探测完成：实时 ${hit.liveSeeders} 活种（采样 ${hit.sampledPeers} 节点，国内 IPv6: 0）`);
      }
      onReRender();
    } catch (e) {
      toast(e.message, 'err');
      if (btn) {
        btn.disabled = false;
        btn.textContent = '探针';
      }
    }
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

  function getTargetDiskInfo(cat) {
    const disk = state.lastDiskSummary || state.status?.disk;
    if (!disk) return null;
    return cat === 'tv' ? (disk.tv || disk.movies || null) : (disk.movies || disk.tv || null);
  }

  function isDiskTightForRelease(sizeBytes, cat) {
    if (!sizeBytes || sizeBytes <= 0) return false;
    const vol = getTargetDiskInfo(cat);
    if (!vol || !vol.totalBytes) return false;
    const bufferBytes = 5 * 1024 * 1024 * 1024; // 5 GiB safety headroom
    return (sizeBytes + bufferBytes) > vol.freeBytes;
  }

  function buildReleaseRowHtml(r, idx, isPrimaryGroup, forcedCategory) {
    const b = r.badges || {};
    const grabbed = state.grabbedGuids.has(r.guid);
    const targetCat = forcedCategory || (r.isTv ? 'tv' : 'movies');
    const diskTight = isDiskTightForRelease(r.sizeBytes, targetCat);
    const probeHash = releaseProbeHash(r);
    const probe = releaseProbeFor(r);
    const isTopPick = isPrimaryGroup && idx === 0 && probe?.speedTier !== 'dead' && !b.russianDubOnly && (b.resolution === '4K' || b.remux);
    const resLabel = b.resolution && b.remux
      ? `${b.resolution} REMUX`
      : b.resolution || (b.remux ? 'REMUX' : '');
    const audioLabel = b.truehd
      ? `TrueHD${b.atmos ? ' Atmos' : ''}`
      : b.ddp
        ? `DD+${b.atmos ? ' Atmos' : ''}`
        : '';

    let probeTagHtml = '';
    if (probe && probe.speedTier && probe.speedTier !== 'unknown') {
      const tip = `BEP 15 实时验活 · 索引站缓存 ${r.seeders} · 实时在线 ${probe.liveSeeders} 做种 / ${probe.liveLeechers} 下载 / 完播 ${probe.liveCompleted}${probe.peerProbed ? ` · 采样 ${probe.sampledPeers} 节点 (IPv6 ${probe.ipv6Peers} / 国内IPv6 ${probe.cnIpv6Peers})` : ''}`;
      probeTagHtml = `<span class="rel-tag probe-${esc(probe.speedTier)}" title="${esc(tip)}">${esc(probe.speedLabel)}</span>`;
    } else if (state.probeLoading && probeHash) {
      probeTagHtml = '<span class="rel-tag probe-loading">验活中...</span>';
    }

    const displaySeeders = probe && probe.trackersResponded > 0 ? probe.liveSeeders : r.seeders;
    const seederDotCls = probe && probe.speedTier === 'dead'
      ? 'dead'
      : displaySeeders < 20
        ? 'low'
        : '';
    const seederText = probe && probe.trackersResponded > 0
      ? `实时 ${displaySeeders} 活种`
      : `${displaySeeders} 做种`;
    const seederTitle = probe && probe.trackersResponded > 0
      ? `索引站原显示 ${r.seeders} 做种；BEP 15 实时在线 ${probe.liveSeeders} 做种 / ${probe.liveLeechers} 下载`
      : '索引站返回做种数';

    return `
      <article class="release-row ${isTopPick ? 'is-top-pick' : ''}">
        <div class="release-main">
          <div class="release-title">${esc(r.title)}</div>
          <div class="release-meta">
            ${isTopPick ? '<span class="rel-tag pick">推荐首选</span>' : ''}
            ${probeTagHtml}
            ${(b.multiIndexerCount || 0) >= 2 ? `<span class="rel-tag multi-idx">${b.multiIndexerCount} 站热种</span>` : ''}
            ${b.russianDubOnly ? '<span class="rel-tag dub-warn" title="该俄区压制源未标明含 Original / ENG 原声，可能仅含俄语配音">可能无英语原声</span>' : ''}
            ${protocolTagHtml(r)}
            ${resLabel ? `<span class="rel-tag spec">${esc(resLabel)}</span>` : ''}
            ${b.dolbyVision ? '<span class="rel-tag gold">Dolby Vision</span>' : b.hdr ? '<span class="rel-tag gold">HDR</span>' : ''}
            ${audioLabel ? `<span class="rel-tag spec">${esc(audioLabel)}</span>` : ''}
            ${b.pureDts ? '<span class="rel-tag dts">纯 DTS</span>' : ''}
            ${diskTight ? '<span class="rel-tag disk-warn">磁盘余量不足</span>' : ''}
            <span class="rel-indexer">${esc(r.indexer)}</span>
            ${probeHash && !probe?.peerProbed
              ? `<button type="button" class="probe-btn-mini" data-probe-hash="${esc(probeHash)}" title="1 秒探测该源是否含国内 IPv6 高速节点">探针</button>`
              : ''}
          </div>
        </div>
        <div class="release-metrics">
          <span class="release-size">${fmtBytes(r.sizeBytes)}</span>
          <span class="release-seeders" title="${esc(seederTitle)}">
            <span class="seeder-dot ${seederDotCls}"></span>
            <span>${seederText}</span>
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

  function renderReleaseCards(container, items, forcedCategory = null, onUpdated = null, animateIn = false) {
    if (!items || !items.length) {
      container.innerHTML = `<div class="empty-box">未找到匹配的片源，可尝试放宽筛选条件或精简片名重试。</div>`;
      return;
    }

    container.innerHTML = `<div class="release-group${animateIn ? ' is-entering' : ''}">${items
      .map((r, i) => buildReleaseRowHtml(r, i, true, forcedCategory))
      .join('')}</div>`;

    $$('[data-goto-downloads]', container).forEach((b) => {
      b.addEventListener('click', () => {
        closeDialog($('#detail-dialog'));
        switchView('downloads');
      });
    });

    $$('[data-probe-hash]', container).forEach((btn) => {
      btn.addEventListener('click', (ev) => {
        ev.stopPropagation();
        const h = btn.dataset.probeHash;
        probeSingleReleasePeers(h, () => {
          if (onUpdated) onUpdated();
          else renderReleaseCards(container, items, forcedCategory);
        }, btn);
      });
    });

    $$('[data-grab-idx]', container).forEach((btn) => {
      btn.addEventListener('click', async () => {
        const rel = items[Number(btn.dataset.grabIdx)];
        if (!rel) return;
        const cat = btn.dataset.grabCat;
        if (isDiskTightForRelease(rel.sizeBytes, cat)) {
          const vol = getTargetDiskInfo(cat);
          const ok = confirm(
            `磁盘余量预警：\n该片源体积约 ${fmtBytes(rel.sizeBytes)}，目标分区 ${vol?.root || ''} 当前仅剩 ${fmtBytes(vol?.freeBytes || 0)}（建议至少预留 5 GB 缓冲）。\n\n是否仍要继续推送下载？`
          );
          if (!ok) return;
        }
        const url = rel.magnetUrl || rel.downloadUrl || '';
        const isEmbedded = (state.status?.downloadEngine || 'embeddedRqbit') === 'embeddedRqbit';
        btn.disabled = true;
        btn.textContent = releaseHasMagnet(rel) ? (isEmbedded ? '推送引擎...' : '唤醒 qB...') : '解析中...';
        try {
          const res = await api('/api/qb/grab', {
            method: 'POST',
            body: JSON.stringify({ url, title: rel.title, category: cat }),
          });
          state.grabbedGuids.add(rel.guid);
          toast(res.message || (isEmbedded ? '已推送至内置 BT 引擎' : '已推送至 qBittorrent'));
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
      const raw = r.indexer || 'Prowlarr';
      raw.split(' + ').forEach((part) => {
        const name = part.trim();
        if (!name || /^\+\d+\s*站$/.test(name)) return;
        counts.set(name, (counts.get(name) || 0) + 1);
      });
    });
    const sorted = Array.from(counts.entries()).sort((a, b) => b[1] - a[1]);
    sel.innerHTML = `<option value="">全部索引站${items.length ? ` (${items.length})` : ''}</option>`
      + sorted.map(([name, cnt]) => `<option value="${esc(name)}">${esc(name)} (${cnt})</option>`).join('');
    state.directFilters.indexer = '';
    sel.value = '';
  }

  async function runDirectSearch(query, forceRefresh = false) {
    const q = (query ?? $('#direct-search-input').value).trim();
    if (!q) return;
    $('#direct-search-input').value = q;
    const listEl = $('#direct-search-results');
    const metaEl = $('#direct-search-meta');
    renderReleaseSkeleton(listEl, q);
    const t0 = performance.now();
    try {
      const refreshParam = forceRefresh ? '&refresh=1' : '';
      const items = await api(`/api/search?q=${encodeURIComponent(q)}&category=${state.directCat}${refreshParam}`);
      state.directResults = items;
      hydrateEmbeddedProbes(items, performance.now() - t0);
      populateIndexerFilter(items);
      applyDirectFilters(true);
      refreshStatus();
    } catch (e) {
      listEl.innerHTML = `<div class="empty-box">搜索失败：${esc(e.message)}</div>`;
      metaEl.textContent = '搜索出错';
    }
  }

  function applyDirectFilters(animateIn = false) {
    const all = state.directResults || [];
    const f = state.directFilters;
    const filtered = sortReleasesPlan2(
      all.filter((r) => {
        if (f.magnetOnly && !releaseHasMagnet(r)) return false;
        if (f.only4k && r.badges?.resolution !== '4K') return false;
        if (f.hideDts && r.badges?.pureDts) return false;
        if (f.indexer && !(r.indexer || 'Prowlarr').includes(f.indexer)) return false;
        return true;
      }),
      f.speedSort
    );
    const metaEl = $('#direct-search-meta');
    if (metaEl && all.length) {
      const magCount = all.filter(releaseHasMagnet).length;
      const torOnly = all.length - magCount;
      const probeHint = state.probeStatusText ? ` · ${state.probeStatusText}` : '';
      metaEl.textContent = `共 ${all.length} 项 (${magCount} 含磁力 / ${torOnly} 纯种子) · 显示 ${filtered.length} 项${probeHint}`;
    } else if (metaEl) {
      metaEl.textContent = '共返回 0 项';
    }
    renderReleaseCards($('#direct-search-results'), filtered, null, () => applyDirectFilters(false), animateIn);
  }

  // ---------- Downloads Tab 2.0 (Tablo + Health + Status Bar + Expandable Inspector Drawer) ----------
  function taskCategoryLabel(cat) {
    if (cat === 'tv') return `剧集 → ${mediaDirFor(true)}`;
    if (cat === 'movies') return `电影 → ${mediaDirFor(false)}`;
    return cat || '默认';
  }

  function pushTabloEvent(kind, text) {
    const now = new Date();
    const ts = `${String(now.getMinutes()).padStart(2, '0')}:${String(now.getSeconds()).padStart(2, '0')}`;
    const last = state.dlEvents[state.dlEvents.length - 1];
    if (last && last.text === text) return;
    state.dlEvents.push({ kind, text, ts });
    if (state.dlEvents.length > 3) state.dlEvents.shift();
  }

  function recordTabloSample(snap) {
    const down = Number(snap.downBps || 0);
    const up = Number(snap.upBps || 0);
    let tag = 'normal';

    if (state.dlPrevOnline === false && snap.online) {
      pushTabloEvent('ok', '▲ 引擎已唤醒');
      tag = 'surge';
    } else if (state.dlPrevOnline === true && !snap.online) {
      pushTabloEvent('normal', '☾ 引擎休眠');
    }
    state.dlPrevOnline = snap.online;

    if (down > state.dlPeakBps && down >= 512 * 1024) {
      const jumped = state.dlPeakBps === 0 || down > state.dlPeakBps * 1.35;
      state.dlPeakBps = down;
      if (jumped) {
        tag = 'surge';
        pushTabloEvent('ok', `▲ 提速峰值 ${fmtSpeed(down)}`);
      }
    }

    (snap.tasks || []).forEach((t) => {
      if ((t.state === 'completed' || t.state === 'pausedUP' || t.progress >= 0.9999)
        && !state.dlPrevCompleted.has(t.hash)) {
        state.dlPrevCompleted.add(t.hash);
        if (state.dlHistory.length > 0) {
          pushTabloEvent('ok', '✓ 已停种入库');
        }
      }
    });

    const activeDl = (snap.tasks || []).some((t) => !t.paused && t.progress < 0.9999);
    if (snap.online && activeDl && down === 0 && (snap.peerBreakdown?.live || 0) === 0) {
      tag = 'warn';
      pushTabloEvent('warn', '! 等待高速节点');
    }

    state.dlHistory.push({ down, up, tag });
    if (state.dlHistory.length > 36) state.dlHistory.shift();

    renderTablo();
  }

  function renderTablo() {
    const barsEl = $('#tablo-bars');
    const peakEl = $('#tablo-peak');
    const evEl = $('#tablo-events');
    if (!barsEl) return;

    const slots = 36;
    const padded = Array(Math.max(0, slots - state.dlHistory.length))
      .fill({ down: 0, up: 0, tag: 'idle' })
      .concat(state.dlHistory);
    const maxVal = Math.max(1024 * 64, ...padded.map((s) => s.down));

    barsEl.innerHTML = padded.map((s) => {
      const pct = s.down > 0 ? Math.max(10, Math.round((s.down / maxVal) * 100)) : 7;
      const cls = s.tag === 'surge'
        ? 'is-surge'
        : s.tag === 'warn'
          ? 'is-warn'
          : s.down > 0
            ? 'is-active'
            : '';
      return `<div class="tablo-bar ${cls}" style="height:${pct}%" title="↓ ${fmtSpeed(s.down)} · ↑ ${fmtSpeed(s.up)}"></div>`;
    }).join('');

    if (peakEl) {
      peakEl.textContent = `峰值 ${fmtSpeed(state.dlPeakBps)}`;
    }
    if (evEl) {
      if (!state.dlEvents.length) {
        evEl.innerHTML = '<span>● 实时采样中（每 2 秒刷新）</span><span>MSE/PE Prefer</span>';
      } else {
        evEl.innerHTML = state.dlEvents
          .map((e) => `<span class="tablo-ev-tag ${e.kind === 'ok' ? 'ok' : e.kind === 'warn' ? 'warn' : ''}">${esc(e.ts)} ${esc(e.text)}</span>`)
          .join('');
      }
    }
  }

  function renderHealthPanel(health) {
    const pill = $('#dl-health-pill');
    const textEl = $('#dl-health-text');
    const gridEl = $('#dl-health-checks');
    if (!pill || !health) return;

    const lvl = health.level || 'idle';
    pill.dataset.level = lvl;
    textEl.textContent = health.headline || '引擎状态正常';

    if (!gridEl) return;
    const checks = health.checks || [];
    gridEl.innerHTML = checks.map((c) => `
      <div class="health-check-card" data-level="${esc(c.level || 'ok')}">
        <div class="health-check-top">
          <span class="health-check-dot"></span>
          <span>${esc(c.title)}</span>
        </div>
        <div class="health-check-detail">${esc(c.detail)}</div>
        ${c.actionLabel && c.actionKind
          ? `<button type="button" class="btn btn-glass btn-sm health-check-action" data-health-action="${esc(c.actionKind)}">${esc(c.actionLabel)}</button>`
          : ''}
      </div>
    `).join('');

    $$('[data-health-action]', gridEl).forEach((btn) => {
      btn.addEventListener('click', async () => {
        const act = btn.dataset.healthAction;
        if (act === 'engines') {
          switchView('engines');
        } else if (act === 'settings') {
          openSettingsDialog();
        } else if (act === 'refresh') {
          loadDownloads();
          toast('已刷新队列与节点状态');
        } else if (act === 'wake') {
          try {
            await api('/api/services/qbittorrent/start', { method: 'POST' });
            toast('正在唤醒内置 BT 引擎...');
            setTimeout(() => { loadDownloads(); refreshStatus(); }, 1500);
          } catch (e) {
            toast(e.message, 'err');
          }
        }
      });
    });
  }

  function renderStatusBar(snap) {
    const nicDot = $('#sb-nic-dot');
    const nicText = $('#sb-nic-text');
    const mseText = $('#sb-mse-text');
    const dhtText = $('#sb-dht-text');
    const peersText = $('#sb-peers-text');
    const disksEl = $('#sb-disks');

    if (nicDot && nicText) {
      if (snap.activeNic) {
        nicDot.className = 'dot ok';
        nicText.textContent = `NIC: ${snap.activeNic} (直连)`;
      } else {
        nicDot.className = 'dot warn';
        nicText.textContent = 'NIC: 默认路由';
      }
    }
    if (mseText) {
      const mode = snap.encryptionMode || 'Prefer';
      mseText.textContent = mode.toLowerCase().includes('libtorrent')
        ? `内核: ${mode}`
        : `加密: MSE/PE (${mode})`;
    }
    if (dhtText) {
      if (!snap.online) {
        dhtText.textContent = '引擎休眠中';
      } else if ((snap.trackerCount || 0) > 0) {
        dhtText.textContent = `DHT: ${snap.dhtNodes || 0} · Tracker: ${snap.trackerCount}`;
      } else {
        dhtText.textContent = `DHT: ${snap.dhtNodes || 0}`;
      }
    }
    if (peersText) {
      const pb = snap.peerBreakdown || {};
      if (!snap.online) {
        peersText.textContent = '节点: 0 活跃';
      } else if ((pb.connecting || 0) > 0) {
        peersText.textContent = `节点: ${pb.live || 0} 活跃 / ${pb.connecting} 连接中 / ${pb.seen || 0} 发现`;
      } else {
        peersText.textContent = `节点: ${pb.live || 0} 活跃 / ${pb.seen || 0} 发现`;
      }
    }
    if (disksEl) {
      const vols = snap.disk?.volumes || [];
      disksEl.innerHTML = vols.map((v) => {
        const cls = v.criticalSpace ? 'error' : v.lowSpace ? 'warn' : '';
        return `<span class="sb-disk-pill ${cls}" title="${esc(v.path)} · 总计 ${fmtBytes(v.totalBytes)} (已用 ${Math.round(v.usedPercent || 0)}%)">${esc(v.root)} ${esc(v.label)} 剩 ${fmtBytes(v.freeBytes)}</span>`;
      }).join('');
    }

    const capKb = Number(snap.uploadLimitKB ?? snap.uploadLimitKb ?? state.status?.uploadLimitKB ?? 500);
    const upCapSpan = $('#stat-up-cap');
    if (upCapSpan) upCapSpan.textContent = capKb > 0 ? String(capKb) : '不限';
    $$('#dl-cap-group .sb-cap-btn').forEach((btn) => {
      btn.classList.toggle('active', Number(btn.dataset.capKb) === capKb);
    });
  }

  function renderDrawerContent(el, hash) {
    const body = $('.drawer-body', el);
    if (!body) return;
    const detail = state.drawerDetails.get(hash);
    if (!detail) {
      body.innerHTML = `<div style="padding:10px 0"><span class="spinner"></span>正在加载节点、Tracker、文件与分片详情...</div>`;
      return;
    }

    const pb = detail.peerBreakdown || {};
    const tabPeersBtn = $('[data-drawer-tab="peers"]', el);
    const tabTrackersBtn = $('[data-drawer-tab="trackers"]', el);
    const tabFilesBtn = $('[data-drawer-tab="files"]', el);
    if (tabPeersBtn) {
      const liveCnt = pb.live || 0;
      const shownCnt = (detail.peers || []).length;
      tabPeersBtn.textContent = liveCnt > shownCnt && shownCnt > 0
        ? `节点 Peers (${liveCnt} · 前 ${shownCnt})`
        : `节点 Peers (${liveCnt || shownCnt})`;
    }
    if (tabTrackersBtn) tabTrackersBtn.textContent = `Trackers (${(detail.trackers || []).length})`;
    if (tabFilesBtn) tabFilesBtn.textContent = `文件 (${(detail.files || []).length})`;

    $$('.drawer-tab', el).forEach((b) => {
      b.classList.toggle('active', b.dataset.drawerTab === state.drawerTab);
    });

    if (state.drawerTab === 'peers') {
      const peers = detail.peers || [];
      if (!peers.length) {
        body.innerHTML = `<div>当前暂无活动节点（已发现 ${pb.seen || 0} · 连接中 ${pb.connecting || 0} · 排队 ${pb.queued || 0}）。</div>`;
        return;
      }
      body.innerHTML = `
        <div class="drawer-table-wrap">
          <table class="drawer-table">
            <thead>
              <tr>
                <th>节点地址</th>
                <th>客户端</th>
                <th>传输</th>
                <th>状态</th>
                <th>已拉取</th>
                <th>已上传</th>
              </tr>
            </thead>
            <tbody>
              ${peers.map((p) => `
                <tr>
                  <td class="mono">${esc(p.addr)}${p.incoming ? ' ↙' : ''}</td>
                  <td>${esc(p.client)}</td>
                  <td>${esc(p.connKind)}</td>
                  <td><span class="peer-state-pill ${esc(p.state)}">${p.state === 'live' ? '活跃' : p.state === 'connecting' ? '连接中' : esc(p.state)}</span></td>
                  <td class="mono">${fmtBytes(p.downloadedBytes)}</td>
                  <td class="mono">${fmtBytes(p.uploadedBytes)}</td>
                </tr>
              `).join('')}
            </tbody>
          </table>
        </div>
      `;
    } else if (state.drawerTab === 'trackers') {
      const trackers = detail.trackers || [];
      if (!trackers.length) {
        body.innerHTML = `<div>暂未加载 Tracker 列表（当前通过 DHT 网络发现节点）。</div>`;
        return;
      }
      body.innerHTML = `<div class="tracker-grid">${trackers.map((u) => `<div class="tracker-chip" title="${esc(u)}">${esc(u)}</div>`).join('')}</div>`;
    } else if (state.drawerTab === 'files') {
      const files = detail.files || [];
      if (!files.length) {
        body.innerHTML = `<div>正在解析种子文件目录，元数据就绪后可按单集勾选下载。</div>`;
        return;
      }
      const dirtySet = state.drawerDirtyFiles.get(hash);
      const isIncluded = (f) => (dirtySet ? dirtySet.has(f.id) : f.included);
      const selectedCount = files.filter(isIncluded).length;
      body.innerHTML = `
        <div class="files-toolbar">
          <span>共 ${files.length} 个文件 · 已勾选 ${selectedCount} 个（可取消不需要的花絮/样片）</span>
          ${dirtySet ? `<button type="button" class="btn btn-primary btn-sm" data-save-files>应用勾选 (${selectedCount})</button>` : ''}
        </div>
        <div class="files-list">
          ${files.map((f) => {
            const inc = isIncluded(f);
            const pct = f.sizeBytes > 0 ? Math.min(100, (f.progressBytes / f.sizeBytes) * 100) : 0;
            return `
              <div class="file-row ${inc ? '' : 'is-skipped'}">
                <label>
                  <input type="checkbox" data-file-id="${f.id}" ${inc ? 'checked' : ''} />
                  <span class="file-row-name" title="${esc(f.path)}">${esc(f.path)}</span>
                </label>
                <div class="file-row-meta">
                  <span>${fmtBytes(f.sizeBytes)}</span>
                  <span style="min-width:44px;text-align:right;color:var(--text)">${pct.toFixed(1)}%</span>
                </div>
              </div>
            `;
          }).join('')}
        </div>
      `;

      $$('input[data-file-id]', body).forEach((cb) => {
        cb.addEventListener('change', () => {
          let cur = state.drawerDirtyFiles.get(hash);
          if (!cur) {
            cur = new Set(files.filter((f) => f.included).map((f) => f.id));
            state.drawerDirtyFiles.set(hash, cur);
          }
          const fid = Number(cb.dataset.fileId);
          if (cb.checked) cur.add(fid);
          else cur.delete(fid);
          renderDrawerContent(el, hash);
        });
      });

      const saveBtn = $('[data-save-files]', body);
      if (saveBtn) {
        saveBtn.addEventListener('click', async () => {
          const cur = state.drawerDirtyFiles.get(hash);
          const ids = cur ? Array.from(cur) : [];
          if (!ids.length) {
            toast('至少需要勾选 1 个文件', 'err');
            return;
          }
          saveBtn.disabled = true;
          saveBtn.textContent = '应用中...';
          try {
            await api(`/api/qb/torrent/${encodeURIComponent(hash)}/files`, {
              method: 'POST',
              body: JSON.stringify({ onlyFiles: ids }),
            });
            state.drawerDirtyFiles.delete(hash);
            toast(`已更新选择性下载（保留 ${ids.length} 个文件）`);
            await fetchExpandedTorrentDetail(hash);
          } catch (e) {
            toast(e.message, 'err');
            saveBtn.disabled = false;
            saveBtn.textContent = `应用勾选 (${ids.length})`;
          }
        });
      }
    } else {
      const buckets = detail.pieceBuckets || [];
      if (!buckets.length) {
        body.innerHTML = `<div>分片信息尚未就绪（解析元数据后显示）。</div>`;
        return;
      }
      body.innerHTML = `
        <div class="piece-meta-row">
          <span>已完成 ${detail.piecesHave || 0} / ${detail.piecesTotal || 0} 分片</span>
          <div class="piece-legend">
            <span><i class="piece-swatch have"></i>已完成</span>
            <span><i class="piece-swatch part"></i>下载中</span>
            <span><i class="piece-swatch miss"></i>待拉取</span>
          </div>
        </div>
        <div class="piece-grid">
          ${buckets.map((code, i) => {
            const cls = code === 2 ? 'have' : code === 1 ? 'part' : '';
            return `<div class="piece-cell ${cls}" title="区块 #${i + 1}"></div>`;
          }).join('')}
        </div>
      `;
    }
  }

  async function fetchExpandedTorrentDetail(hash) {
    if (!hash || state.expandedTaskHash !== hash) return;
    try {
      const detail = await api(`/api/qb/torrent/${encodeURIComponent(hash)}/details`);
      state.drawerDetails.set(hash, detail);
      const node = $(`#downloads-list [data-task-hash="${CSS.escape(hash)}"]`);
      if (node && state.expandedTaskHash === hash) {
        renderDrawerContent(node, hash);
      }
    } catch (e) {
      const node = $(`#downloads-list [data-task-hash="${CSS.escape(hash)}"]`);
      const body = node ? $('.drawer-body', node) : null;
      if (body && !state.drawerDetails.has(hash)) {
        body.innerHTML = `<div style="color:var(--text-faint)">${esc(e.message)}</div>`;
      }
    }
  }

  function toggleTaskDrawer(hash) {
    const prev = state.expandedTaskHash;
    state.expandedTaskHash = prev === hash ? null : hash;
    $$('#downloads-list [data-task-hash]').forEach((node) => {
      const isExp = node.dataset.taskHash === state.expandedTaskHash;
      node.classList.toggle('is-expanded', isExp);
      const drawer = $('.task-drawer', node);
      if (drawer) drawer.hidden = !isExp;
      if (isExp) renderDrawerContent(node, hash);
    });
    if (state.expandedTaskHash) {
      fetchExpandedTorrentDetail(state.expandedTaskHash);
    }
  }

  function createQueueItemEl(t) {
    const el = document.createElement('article');
    el.className = 'queue-item';
    el.dataset.taskHash = t.hash;
    const isExp = state.expandedTaskHash === t.hash;
    if (isExp) el.classList.add('is-expanded');

    el.innerHTML = `
      <div class="queue-main">
        <div class="queue-top">
          <div class="queue-title-wrap">
            <span class="queue-chevron" aria-hidden="true">▸</span>
            <div class="queue-name"></div>
          </div>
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
      </div>
      <div class="task-drawer" ${isExp ? '' : 'hidden'}>
        <div class="drawer-tabs-bar">
          <div class="drawer-tabs">
            <button type="button" class="drawer-tab active" data-drawer-tab="peers">节点 Peers</button>
            <button type="button" class="drawer-tab" data-drawer-tab="trackers">Trackers</button>
            <button type="button" class="drawer-tab" data-drawer-tab="files">文件</button>
            <button type="button" class="drawer-tab" data-drawer-tab="pieces">分片热力图</button>
          </div>
          <span style="font-size:11.5px;color:var(--text-faint)">点击任务栏可收起</span>
        </div>
        <div class="drawer-body"></div>
      </div>
    `;

    $('.queue-main', el).addEventListener('click', (ev) => {
      if (ev.target.closest('button')) return;
      toggleTaskDrawer(t.hash);
    });

    $$('.drawer-tab', el).forEach((tabBtn) => {
      tabBtn.addEventListener('click', () => {
        state.drawerTab = tabBtn.dataset.drawerTab;
        renderDrawerContent(el, t.hash);
      });
    });

    $('[data-qb-toggle]', el).addEventListener('click', async (ev) => {
      ev.stopPropagation();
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

    $('[data-qb-del]', el).addEventListener('click', async (ev) => {
      ev.stopPropagation();
      const deleteFiles = confirm('是否同时删除硬盘上已下载的文件？\n确定 = 删除文件；取消 = 仅移除任务。');
      try {
        await api('/api/qb/delete', {
          method: 'POST',
          body: JSON.stringify({ hash: t.hash, deleteFiles }),
        });
        if (state.expandedTaskHash === t.hash) state.expandedTaskHash = null;
        state.drawerDetails.delete(t.hash);
        state.drawerDirtyFiles.delete(t.hash);
        toast('任务已移除');
        loadDownloads();
      } catch (e) {
        toast(e.message, 'err');
      }
    });

    patchQueueItemEl(el, t);
    if (isExp) renderDrawerContent(el, t.hash);
    return el;
  }

  function taskStateLabel(raw) {
    const map = {
      metaDL: '解析元数据',
      downloading: '下载中',
      stalledDL: '等待节点',
      pausedDL: '已暂停',
      stoppedDL: '已暂停',
      pausedUP: '已完成(已停种)',
      stoppedUP: '已完成(已停种)',
      stalledUP: '已完成(待停种)',
      uploading: '校验收尾',
      checkingDL: '校验中',
      checkingUP: '校验中',
      checkingResumeData: '恢复校验',
      allocating: '分配空间',
      moving: '移入影库',
      queuedDL: '排队中',
      completed: '已入库',
      error: '异常',
      missingFiles: '文件缺失',
    };
    return map[raw] || raw || '处理中';
  }

  function patchQueueItemEl(el, t) {
    const pct = Math.round((t.progress || 0) * 1000) / 10;
    $('.queue-name', el).textContent = t.name;
    const toggleBtn = $('[data-qb-toggle]', el);
    toggleBtn.dataset.paused = t.paused ? '1' : '0';
    toggleBtn.textContent = t.paused ? '继续' : '暂停';
    $('.queue-bar-fill', el).style.width = `${pct}%`;
    $('.q-left', el).innerHTML = `${pct.toFixed(1)}% · ${fmtBytes(t.sizeBytes)} · <span class="spec-badge">${esc(taskCategoryLabel(t.category))}</span>`;
    const seedsText = `${t.seeds || 0} 节点`;
    $('.q-right', el).textContent = `↓ ${fmtSpeed(t.dlspeedBps)} · ↑ ${fmtSpeed(t.upspeedBps)} · ${seedsText} · 剩余 ${fmtEta(t.etaSecs)} · ${taskStateLabel(t.state)}`;
  }

  async function loadDownloads() {
    try {
      const snap = await api('/api/qb/snapshot');
      if (snap.disk) state.lastDiskSummary = snap.disk;
      const isEmbedded = (state.status?.downloadEngine || 'qbittorrent') === 'embeddedRqbit';
      const engineLabel = isEmbedded ? '内置 BT 引擎' : 'qBittorrent';
      const badge = $('#nav-dl-badge');
      const activeCount = (snap.tasks || []).filter((t) => !t.paused && t.progress < 0.9999).length;
      badge.hidden = activeCount === 0;
      badge.textContent = String(activeCount);

      $('#stat-down').textContent = fmtSpeed(snap.downBps);
      const downSub = $('#stat-down-sub');
      if (downSub) {
        const pb = snap.peerBreakdown || {};
        if (!snap.online) {
          downSub.textContent = '点击片源或手动唤醒后即刻直连';
        } else if (isEmbedded) {
          downSub.textContent = `${pb.live || 0} 活跃节点 · TCP ${pb.liveTcp || 0} / uTP ${pb.liveUtp || 0}`;
        } else {
          downSub.textContent = `${pb.live || 0} 活跃节点（做种 ${pb.liveSeeders || 0}）· libtorrent 2.0`;
        }
      }
      $('#stat-up').textContent = fmtSpeed(snap.upBps);
      $('#stat-count').textContent = snap.online
        ? `${snap.tasks.length} 个任务 · 完播自动停种`
        : '深度休眠 (0 MB)';

      recordTabloSample(snap);
      renderHealthPanel(snap.health);
      renderStatusBar(snap);

      const list = $('#downloads-list');
      if (!snap.online) {
        state.expandedTaskHash = null;
        if (!$('#dl-wake-qb', list)) {
          list.innerHTML = `
            <div class="empty-box">
              ${engineLabel} 当前处于 <strong>深度休眠状态（0 MB 内存）</strong>，点片下载时将自动冷启。
              <button type="button" class="btn btn-sm btn-primary" id="dl-wake-qb" style="margin-left:10px">手动唤醒</button>
            </div>
          `;
          $('#dl-wake-qb', list)?.addEventListener('click', async () => {
            try {
              await api('/api/services/qbittorrent/start', { method: 'POST' });
              toast(`正在唤醒 ${engineLabel}...`);
              setTimeout(() => { loadDownloads(); refreshStatus(); }, 1800);
            } catch (e) {
              toast(e.message, 'err');
            }
          });
        }
        return;
      }

      if (!snap.tasks.length) {
        state.expandedTaskHash = null;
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
        if (!seen.has(hash)) {
          node.remove();
          if (state.expandedTaskHash === hash) state.expandedTaskHash = null;
        }
      });

      if (state.expandedTaskHash && seen.has(state.expandedTaskHash)) {
        fetchExpandedTorrentDetail(state.expandedTaskHash);
      }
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
  function renderSettingsDiskMeters(disk) {
    const box = $('#set-disk-meters');
    if (!box) return;
    const vols = disk?.volumes || [];
    if (!vols.length) {
      box.hidden = true;
      box.innerHTML = '';
      return;
    }
    box.hidden = false;
    box.innerHTML = vols.map((v) => {
      const cls = v.criticalSpace ? 'error' : v.lowSpace ? 'warn' : '';
      const pct = Math.min(100, Math.max(2, Math.round(v.usedPercent || 0)));
      return `
        <div class="disk-meter-card ${cls}">
          <div class="disk-meter-top">
            <span class="disk-meter-title">${esc(v.root)} ${esc(v.label)}</span>
            <span class="disk-meter-free">剩余 <strong>${fmtBytes(v.freeBytes)}</strong> / ${fmtBytes(v.totalBytes)}（已用 ${pct}%）</span>
          </div>
          <div class="disk-meter-bar"><div class="disk-meter-fill" style="width:${pct}%"></div></div>
        </div>
      `;
    }).join('');
  }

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
      $('#set-download-engine').value = snap.downloadEngine || 'embeddedRqbit';
      $('#set-tmdb-status').textContent = snap.hasTmdbKey
        ? '✓ 已配置 TMDB Key（留空保留现有 Key；输入 __CLEAR__ 可清除）'
        : '尚未配置 TMDB Key（填入后立即解锁 4K 影院海报墙）';
      $('#set-jellyfin-status').textContent = snap.hasJellyfinKey
        ? '✓ 已配置 Jellyfin API Key（下完原子入库后自动触发 /Library/Refresh）'
        : '未配置（可在 Jellyfin 控制台 → API 密钥创建，填入后入库自动刷海报）';
      renderSettingsDiskMeters(state.lastDiskSummary || snap.disk);
    }
    $('#set-tmdb-key').value = '';
    $('#set-jellyfin-key').value = '';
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
          jellyfinApiKey: $('#set-jellyfin-key').value.trim(),
          downloadEngine: $('#set-download-engine').value,
          idleSleepMins: Number($('#set-idle-mins').value) || 0,
          uploadLimitKB: Math.max(0, Number($('#set-upload-limit').value) || 0),
        }),
      });
      await api('/api/autostart', {
        method: 'POST',
        body: JSON.stringify({ enabled: $('#set-autostart').checked }),
      });
      toast('设置已保存并热生效');
      await closeDialog($('#settings-dialog'));
      await refreshStatus();
      loadNetworkAdapters();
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
    $('#direct-search-form').addEventListener('submit', (ev) => { ev.preventDefault(); runDirectSearch(undefined, true); });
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
    wireFilterPill('#filter-speed-sort', 'speedSort');
    wireFilterPill('#filter-magnet-only', 'magnetOnly');
    wireFilterPill('#filter-4k-only', 'only4k');
    wireFilterPill('#filter-c5-only', 'hideDts');
    $('#filter-indexer').addEventListener('change', (ev) => {
      state.directFilters.indexer = ev.target.value;
      applyDirectFilters();
    });

    // Download controls + Health popover + Quick upload limit switcher
    const toggleHealthPop = (forceState) => {
      const pop = $('#dl-health-popover');
      const pill = $('#dl-health-pill');
      if (!pop || !pill) return;
      state.healthOpen = typeof forceState === 'boolean' ? forceState : !state.healthOpen;
      pop.hidden = !state.healthOpen;
      pill.setAttribute('aria-expanded', String(state.healthOpen));
    };
    $('#dl-health-pill')?.addEventListener('click', () => toggleHealthPop());
    $('#dl-health-close')?.addEventListener('click', () => toggleHealthPop(false));
    $$('#dl-cap-group .sb-cap-btn').forEach((btn) => {
      btn.addEventListener('click', () => setQuickUploadCap(Number(btn.dataset.capKb)));
    });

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
