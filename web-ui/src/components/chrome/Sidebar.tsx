import { useEffect, useRef, useState } from 'react';
import {
  ChevronLeft,
  Disc3,
  Download,
  Home,
  RefreshCw,
  Search,
  Settings,
  Zap,
} from 'lucide-react';
import { GlassTabs } from '@/components/liquid-glass';
import { BRAND_LABELS } from '@/lib/format';
import type { NavView } from '@/lib/types';

export interface SidebarProps {
  open: boolean;
  pinned: boolean;
  view: NavView;
  activeBrand: string | null;
  activeDownloadCount: number;
  onOpen: (pin: boolean) => void;
  onClose: () => void;
  onSelectView: (view: NavView) => void;
  onSelectBrand: (brandKey: string) => void;
  onOpenSpotlight: () => void;
  onShuffleArtwork: () => void;
  onOpenSettings: () => void;
}

export function Sidebar({
  open,
  pinned,
  view,
  activeBrand,
  activeDownloadCount,
  onOpen,
  onClose,
  onSelectView,
  onSelectBrand,
  onOpenSpotlight,
  onShuffleArtwork,
  onOpenSettings,
}: SidebarProps) {
  const closeTimerRef = useRef<number | null>(null);
  const brandListRef = useRef<HTMLDivElement | null>(null);
  const [brandHover, setBrandHover] = useState<{ y: number; h: number; visible: boolean }>({
    y: 0,
    h: 34,
    visible: false,
  });

  useEffect(() => {
    if (!open) {
      setBrandHover((prev) => (prev.visible ? { ...prev, visible: false } : prev));
      const id = window.requestAnimationFrame(() => {
        window.dispatchEvent(new Event('resize'));
      });
      return () => window.cancelAnimationFrame(id);
    }
  }, [open]);

  const scheduleClose = () => {
    if (pinned) return;
    if (closeTimerRef.current) window.clearTimeout(closeTimerRef.current);
    closeTimerRef.current = window.setTimeout(() => onClose(), 260);
  };

  const cancelClose = () => {
    if (closeTimerRef.current) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  };

  return (
    <>
      {/* Left-edge 18px invisible hover hotzone (Apple TV auto-reveal sidebar) */}
      <div
        aria-hidden="true"
        className="fixed inset-y-0 left-0 z-40 w-[18px]"
        onPointerEnter={() => {
          cancelClose();
          onOpen(false);
        }}
      />

      {/* Backdrop scrim when pinned */}
      <div
        aria-hidden="true"
        data-glass-skip=""
        onClick={onClose}
        className={`fixed inset-0 z-40 bg-black/35 transition-opacity duration-200 ${
          open && pinned ? 'opacity-100 pointer-events-auto' : 'opacity-0 pointer-events-none'
        }`}
      />

      {/* Plain Structural Floating Sidebar + Official Vertical GlassTabs Travelling Lens */}
      <aside
        aria-label="主导航侧边栏"
        data-glass-skip=""
        data-open={open ? 'true' : 'false'}
        onPointerEnter={cancelClose}
        onPointerLeave={scheduleClose}
        className="sidebar-drawer fixed top-4 bottom-4 left-4 z-50 flex w-[252px] flex-col rounded-[26px] border border-black/10 bg-[#f6f7f9]/96 p-3.5 text-neutral-900 shadow-2xl shadow-black/15 dark:border-white/12 dark:bg-[#121318]/96 dark:text-[#f5f5f7] dark:shadow-black/75"
      >
        {/* Brand Header */}
        <div className="mb-3 flex items-center gap-2.5 px-1.5 pt-0.5">
          <img
            src="/icon.png"
            alt="LightingArrs"
            className="size-7 shrink-0 rounded-lg object-cover shadow"
          />
          <span className="text-[15px] font-bold tracking-tight">
            Lighting<span className="font-medium opacity-55">Arrs</span>
          </span>
          <button
            type="button"
            onClick={onClose}
            title="收起侧边栏"
            aria-label="收起侧边栏"
            className="ml-auto grid size-7 place-items-center rounded-full opacity-65 transition-colors hover:bg-black/8 hover:opacity-100 dark:hover:bg-white/12"
          >
            <ChevronLeft className="size-4" />
          </button>
        </div>

        {/* Quick Search Trigger */}
        <button
          type="button"
          onClick={() => {
            onClose();
            onOpenSpotlight();
          }}
          className="mb-2.5 flex h-9 w-full items-center gap-2.5 rounded-xl border border-black/8 bg-black/[0.04] px-3 text-[13px] font-medium text-neutral-700 transition-colors hover:bg-black/[0.08] dark:border-white/10 dark:bg-white/[0.05] dark:text-white/80 dark:hover:bg-white/[0.10]"
        >
          <Search className="size-3.5 opacity-70" />
          <span>搜索片库或指令</span>
          <kbd className="ml-auto rounded bg-black/8 px-1.5 py-0.5 font-mono text-[11px] opacity-65 dark:bg-white/10">
            /
          </kbd>
        </button>

        {/* Scrollable body — keep overflow-visible around GlassTabs! */}
        <div className="flex flex-1 flex-col gap-3 overflow-y-auto overflow-x-visible pr-0.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          {/* Primary Navigation with Official Vertical GlassTabs (opaque dark highlight to avoid white flash!) */}
          <div className="overflow-visible">
            <GlassTabs<NavView>
              aria-label="主视图导航"
              orientation="vertical"
              size="lg"
              value={activeBrand ? null : view}
              onValueChange={(next) => {
                onSelectView(next);
                onClose();
              }}
              className="w-full"
              highlightClassName="bg-white shadow-sm dark:bg-[#2a2d36]"
              options={[
                { value: 'discover', label: '首页', icon: <Home className="size-4" /> },
                { value: 'search', label: '片源搜索', icon: <Disc3 className="size-4" /> },
                {
                  value: 'downloads',
                  label: activeDownloadCount > 0 ? `下载队列 (${activeDownloadCount})` : '下载队列',
                  icon: <Download className="size-4" />,
                },
                { value: 'engines', label: '引擎', icon: <Zap className="size-4" /> },
              ]}
            />
          </div>

          <div className="h-px bg-black/8 dark:bg-white/10" />

          {/* Studio Brand Discovery */}
          <div className="space-y-1">
            <div className="px-2.5 text-[11px] font-semibold tracking-widest uppercase opacity-45">
              厂牌精选
            </div>
            <div
              ref={brandListRef}
              className="relative flex flex-col gap-0.5"
              onPointerLeave={() => setBrandHover((prev) => ({ ...prev, visible: false }))}
            >
              <span
                aria-hidden="true"
                className="sidebar-hover-pill pointer-events-none absolute inset-x-0 top-0 rounded-xl bg-black/[0.06] dark:bg-white/[0.09]"
                style={{
                  height: `${brandHover.h}px`,
                  transform: `translate3d(0, ${brandHover.y}px, 0)`,
                  opacity: brandHover.visible ? 1 : 0,
                }}
              />
              {Object.entries(BRAND_LABELS).map(([key, label]) => {
                const isActive = activeBrand === key;
                return (
                  <button
                    key={key}
                    type="button"
                    onPointerEnter={(ev) => {
                      const btn = ev.currentTarget;
                      setBrandHover({
                        y: btn.offsetTop,
                        h: btn.offsetHeight,
                        visible: !isActive,
                      });
                    }}
                    onFocus={(ev) => {
                      const btn = ev.currentTarget;
                      setBrandHover({
                        y: btn.offsetTop,
                        h: btn.offsetHeight,
                        visible: !isActive,
                      });
                    }}
                    onClick={() => {
                      onSelectBrand(key);
                      onClose();
                    }}
                    className={`relative z-10 flex h-8.5 w-full min-w-0 items-center rounded-xl px-3 text-left text-[13px] font-medium transition-colors ${
                      isActive
                        ? 'bg-neutral-900 text-white dark:bg-white dark:text-neutral-950'
                        : 'text-neutral-700 hover:text-neutral-900 dark:text-white/75 dark:hover:text-white'
                    }`}
                  >
                    <span className="truncate" title={label}>{label}</span>
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        {/* Footer Utilities */}
        <div className="mt-2.5 flex flex-col gap-1 border-t border-black/8 pt-2.5 dark:border-white/10">
          <button
            type="button"
            onClick={() => {
              onClose();
              onShuffleArtwork();
            }}
            className="flex h-9 items-center gap-2.5 rounded-xl px-3 text-[13px] font-medium text-neutral-700 transition-colors hover:bg-black/6 dark:text-white/80 dark:hover:bg-white/10 dark:hover:text-white"
          >
            <RefreshCw className="size-4 opacity-75" />
            <span>换一批剧照</span>
          </button>
          <button
            type="button"
            id="open-settings-btn"
            onClick={() => {
              onClose();
              onOpenSettings();
            }}
            className="flex h-9 items-center gap-2.5 rounded-xl px-3 text-[13px] font-medium text-neutral-700 transition-colors hover:bg-black/6 dark:text-white/80 dark:hover:bg-white/10 dark:hover:text-white"
          >
            <Settings className="size-4 opacity-75" />
            <span>设置</span>
          </button>
        </div>
      </aside>
    </>
  );
}
