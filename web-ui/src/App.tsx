import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { GlassToaster, toast } from '@/components/liquid-glass/glass-toast';
import { FloatingHeader } from '@/components/chrome/FloatingHeader';
import { Sidebar } from '@/components/chrome/Sidebar';
import { useDownloads, useStatus } from '@/hooks/useAppState';
import { useTheme } from '@/hooks/useTheme';
import { apiJson } from '@/lib/api';
import { buildSpotlightCommands } from '@/lib/commands';
import type {
  HomeDiscoverPayload,
  MediaCard,
  NavView,
  ReleaseProbe,
  TorrentTask,
} from '@/lib/types';
import { DeleteTaskModal } from '@/modals/DeleteTaskModal';
import { DetailModal, type DetailTarget } from '@/modals/DetailModal';
import { SettingsModal } from '@/modals/SettingsModal';
import { SpotlightModal } from '@/modals/SpotlightModal';
import { DiscoverView } from '@/views/DiscoverView';
import { DownloadsView } from '@/views/DownloadsView';
import { EnginesView } from '@/views/EnginesView';
import { SearchView } from '@/views/SearchView';

export default function App() {
  const { mode: themeMode, cycleMode, isDark } = useTheme();
  const { status, setStatus, refreshStatus } = useStatus();

  const [view, setView] = useState<NavView>('discover');
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [sidebarPinned, setSidebarPinned] = useState(false);

  const [home, setHome] = useState<HomeDiscoverPayload | null>(null);
  const [loadingHome, setLoadingHome] = useState(true);
  const [homeError, setHomeError] = useState<string | null>(null);
  const [artSeed, setArtSeed] = useState(() => Math.floor(Math.random() * 100));

  const [activeBrand, setActiveBrand] = useState<string | null>(null);
  const [brandCards, setBrandCards] = useState<MediaCard[]>([]);
  const [loadingBrand, setLoadingBrand] = useState(false);
  const brandCacheRef = useRef<Map<string, MediaCard[]>>(new Map());
  const brandReqSeqRef = useRef(0);

  const [searchSeedQuery, setSearchSeedQuery] = useState('');
  const [searchSeedSeq, setSearchSeedSeq] = useState(0);

  const [spotlightOpen, setSpotlightOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [detailTarget, setDetailTarget] = useState<DetailTarget | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<TorrentTask | null>(null);

  const probeCacheRef = useRef<Map<string, ReleaseProbe>>(new Map());
  const [, bumpProbeTick] = useState(0);
  const [grabbedGuids, setGrabbedGuids] = useState<Set<string>>(() => new Set());

  const {
    snapshot: dlSnapshot,
    history: dlHistory,
    events: dlEvents,
    peakBps,
    refreshDownloads,
  } = useDownloads(view === 'downloads');

  const loadHome = useCallback(async () => {
    setLoadingHome(true);
    setHomeError(null);
    try {
      const data = await apiJson<HomeDiscoverPayload>('/api/tmdb/home');
      setHome(data);
    } catch (e) {
      setHomeError((e as Error).message);
    } finally {
      setLoadingHome(false);
    }
  }, []);

  useEffect(() => {
    loadHome();
  }, [loadHome]);

  // Global keyboard shortcuts: / or Ctrl/Cmd+K -> Spotlight, Esc -> close sidebar
  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape' && sidebarOpen) {
        setSidebarOpen(false);
        setSidebarPinned(false);
      }
      const tag = (document.activeElement as HTMLElement | null)?.tagName;
      if (
        (ev.key === '/' || ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'k')) &&
        tag !== 'INPUT' &&
        tag !== 'TEXTAREA'
      ) {
        ev.preventDefault();
        setSidebarOpen(false);
        setSidebarPinned(false);
        setSpotlightOpen(true);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [sidebarOpen]);

  const handleSelectBrand = useCallback(async (brandKey: string) => {
    setView('discover');
    setActiveBrand(brandKey);
    const cached = brandCacheRef.current.get(brandKey);
    if (cached && cached.length > 0) {
      setBrandCards(cached);
      setLoadingBrand(false);
      return;
    }
    const reqSeq = ++brandReqSeqRef.current;
    setLoadingBrand(true);
    setBrandCards([]);
    try {
      const cards = await apiJson<MediaCard[]>(`/api/tmdb/brand/${brandKey}`);
      const list = cards || [];
      brandCacheRef.current.set(brandKey, list);
      if (brandReqSeqRef.current === reqSeq) {
        setBrandCards(list);
      }
    } catch (e) {
      if (brandReqSeqRef.current === reqSeq) {
        toast.error(`加载厂牌失败：${(e as Error).message}`);
      }
    } finally {
      if (brandReqSeqRef.current === reqSeq) {
        setLoadingBrand(false);
      }
    }
  }, []);

  const handleSetUploadCap = useCallback(
    async (kb: number) => {
      try {
        await apiJson('/api/settings', {
          method: 'POST',
          body: JSON.stringify({ uploadLimitKB: kb }),
        });
        setStatus((prev) =>
          prev ? { ...prev, uploadLimitKB: kb, uploadLimitKb: kb } : prev,
        );
        toast.success(
          kb > 0 ? `上传限速已设为 ${kb} KB/s` : '已取消上传限速',
        );
        refreshDownloads();
        refreshStatus();
      } catch (e) {
        toast.error((e as Error).message);
      }
    },
    [refreshDownloads, refreshStatus, setStatus],
  );

  const spotlightCommands = useMemo(
    () =>
      buildSpotlightCommands({
        onGoDownloads: () => setView('downloads'),
        onGoEngines: () => setView('engines'),
        onOpenSettings: () => setSettingsOpen(true),
        onPauseAll: async () => {
          await apiJson('/api/qb/pause', {
            method: 'POST',
            body: JSON.stringify({ hashes: 'all', paused: true }),
          });
          toast.success('已暂停全部任务');
          refreshDownloads();
        },
        onResumeAll: async () => {
          await apiJson('/api/qb/pause', {
            method: 'POST',
            body: JSON.stringify({ hashes: 'all', paused: false }),
          });
          toast.success('已恢复全部任务');
          refreshDownloads();
        },
        onSetUploadCap: handleSetUploadCap,
        onSleepAll: async () => {
          await apiJson('/api/services/all/stop', { method: 'POST' });
          toast.success('已休眠全部引擎');
          window.setTimeout(() => {
            refreshStatus();
            refreshDownloads();
          }, 900);
        },
        onWakeDownloadEngine: async () => {
          await apiJson('/api/services/qbittorrent/start', { method: 'POST' });
          toast.success('正在启动下载引擎...');
          setView('downloads');
          window.setTimeout(() => {
            refreshStatus();
            refreshDownloads();
          }, 1500);
        },
      }),
    [handleSetUploadCap, refreshDownloads, refreshStatus],
  );

  const activeDownloadCount = useMemo(
    () => (dlSnapshot?.tasks || []).filter((t) => !t.paused && t.progress < 0.9999).length,
    [dlSnapshot],
  );

  const handleProbeUpdated = useCallback((hash: string, probe: ReleaseProbe) => {
    probeCacheRef.current.set(hash, probe);
    bumpProbeTick((n) => n + 1);
  }, []);

  const handleGrabbed = useCallback((guid: string) => {
    setGrabbedGuids((prev) => new Set(prev).add(guid));
  }, []);

  const handleDeleteTask = useCallback(
    async (hash: string, deleteFiles: boolean) => {
      await apiJson('/api/qb/delete', {
        method: 'POST',
        body: JSON.stringify({ hash, deleteFiles }),
      });
      toast.success(deleteFiles ? '已删除任务和本地文件' : '已移除任务');
      refreshDownloads();
    },
    [refreshDownloads],
  );

  const diskSummary = dlSnapshot?.disk || status?.disk;
  const viewKey = view === 'discover' && activeBrand ? `brand:${activeBrand}` : view;

  useEffect(() => {
    const id = window.requestAnimationFrame(() => {
      window.dispatchEvent(new Event('resize'));
    });
    return () => window.cancelAnimationFrame(id);
  }, [viewKey]);

  return (
    <div className="min-h-dvh bg-[#f2f4f7] text-neutral-900 transition-colors duration-300 dark:bg-black dark:text-[#f5f5f7]">
      <FloatingHeader
        view={view}
        sidebarOpen={sidebarOpen}
        status={status}
        themeMode={themeMode}
        isDark={isDark}
        onToggleSidebar={() => {
          setSidebarPinned(true);
          setSidebarOpen(true);
        }}
        onOpenSpotlight={() => setSpotlightOpen(true)}
        onGoEngines={() => {
          setActiveBrand(null);
          setView('engines');
        }}
        onCycleTheme={cycleMode}
      />

      <Sidebar
        open={sidebarOpen}
        pinned={sidebarPinned}
        view={view}
        activeBrand={activeBrand}
        activeDownloadCount={activeDownloadCount}
        onOpen={(pin) => {
          if (pin) setSidebarPinned(true);
          setSidebarOpen(true);
        }}
        onClose={() => {
          setSidebarOpen(false);
          setSidebarPinned(false);
        }}
        onSelectView={(next) => {
          if (next === 'discover') setActiveBrand(null);
          setView(next);
        }}
        onSelectBrand={handleSelectBrand}
        onOpenSpotlight={() => setSpotlightOpen(true)}
        onShuffleArtwork={() => {
          setArtSeed((s) => s + 1);
          toast.success('已更换剧照');
        }}
        onOpenSettings={() => setSettingsOpen(true)}
      />

      <main>
        <div key={viewKey} className="view-enter">
          {view === 'discover' && (
          <DiscoverView
            home={home}
            loadingHome={loadingHome}
            homeError={homeError}
            status={status}
            artSeed={artSeed}
            activeBrand={activeBrand}
            brandCards={brandCards}
            loadingBrand={loadingBrand}
            onSelectBrand={handleSelectBrand}
            onClearBrand={() => setActiveBrand(null)}
            onOpenTitle={(card, autoSearch, lockedBackdropPath) =>
              setDetailTarget({
                type: 'title',
                kind: card.kind,
                id: card.id,
                seed: card,
                autoSearch,
                lockedBackdropPath,
              })
            }
            onOpenSettings={() => setSettingsOpen(true)}
            onGoEngines={() => setView('engines')}
          />
        )}

        {view === 'search' && (
          <SearchView
            initialQuery={searchSeedQuery}
            initialQuerySeq={searchSeedSeq}
            status={status}
            disk={diskSummary}
            probeCache={probeCacheRef.current}
            grabbedGuids={grabbedGuids}
            onProbeUpdated={handleProbeUpdated}
            onGrabbed={handleGrabbed}
            onGoDownloads={() => setView('downloads')}
            onRefreshStatus={refreshStatus}
          />
        )}

        {view === 'downloads' && (
          <DownloadsView
            status={status}
            snapshot={dlSnapshot}
            history={dlHistory}
            events={dlEvents}
            peakBps={peakBps}
            onRefresh={refreshDownloads}
            onRefreshStatus={refreshStatus}
            onSetUploadCap={handleSetUploadCap}
            onRequestDeleteTask={setDeleteTarget}
            onGoEngines={() => setView('engines')}
            onOpenSettings={() => setSettingsOpen(true)}
          />
        )}

        {view === 'engines' && (
          <EnginesView
            active={view === 'engines'}
            status={status}
            onRefreshStatus={refreshStatus}
            onGoDownloads={() => setView('downloads')}
            onOpenSettings={() => setSettingsOpen(true)}
          />
        )}
        </div>
      </main>

      {/* Modals */}
      <SpotlightModal
        open={spotlightOpen}
        status={status}
        isDark={isDark}
        commands={spotlightCommands}
        onClose={() => setSpotlightOpen(false)}
        onSelectBrand={handleSelectBrand}
        onDirectSearch={(q) => {
          setView('search');
          if (q) {
            setSearchSeedQuery(q);
            setSearchSeedSeq((n) => n + 1);
          }
        }}
        onOpenTitle={(card) =>
          setDetailTarget({ type: 'title', kind: card.kind, id: card.id, seed: card })
        }
        onOpenPerson={(id) => setDetailTarget({ type: 'person', id })}
      />

      <DetailModal
        target={detailTarget}
        status={status}
        disk={diskSummary}
        probeCache={probeCacheRef.current}
        grabbedGuids={grabbedGuids}
        onClose={() => setDetailTarget(null)}
        onSelectTarget={setDetailTarget}
        onProbeUpdated={handleProbeUpdated}
        onGrabbed={handleGrabbed}
        onGoDownloads={() => setView('downloads')}
        onRefreshStatus={refreshStatus}
      />

      <SettingsModal
        open={settingsOpen}
        status={status}
        disk={diskSummary}
        isDark={isDark}
        onClose={() => setSettingsOpen(false)}
        onSaved={async () => {
          await refreshStatus();
          await loadHome();
        }}
      />

      <DeleteTaskModal
        task={deleteTarget}
        onClose={() => setDeleteTarget(null)}
        onDelete={handleDeleteTask}
      />

      {/* Official Liquid Glass Stacked Toaster */}
      <GlassToaster side="bottom" align="end" />
    </div>
  );
}
