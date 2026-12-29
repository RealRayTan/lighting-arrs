import { useEffect, useRef, useState } from 'react';
import { ChevronLeft, ChevronRight, Info, Loader2, Pause, Play } from 'lucide-react';
import {
  GlassButton,
  GlassButtonGroup,
  GlassButtonGroupItem,
  GlassButtonGroupSeparator,
  GlassTabs,
} from '@/components/liquid-glass';
import { MagneticPill } from '@/components/shared/MagneticPill';
import { MediaCard3D } from '@/components/shared/MediaCard3D';
import { ZhHeading } from '@/components/shared/ZhHeading';
import { pickBackdropPath, tmdbProxyImg } from '@/lib/api';
import { BRAND_LABELS } from '@/lib/format';
import type { HomeDiscoverPayload, MediaCard, StackSnapshot } from '@/lib/types';

export interface DiscoverViewProps {
  home: HomeDiscoverPayload | null;
  loadingHome: boolean;
  homeError: string | null;
  status: StackSnapshot | null;
  artSeed: number;
  activeBrand: string | null;
  brandCards: MediaCard[];
  loadingBrand: boolean;
  onSelectBrand: (brandKey: string) => void;
  onClearBrand: () => void;
  onOpenTitle: (card: MediaCard, autoSearch: boolean, lockedBackdropPath: string) => void;
  onOpenSettings: () => void;
  onGoEngines: () => void;
}

export function DiscoverView({
  home,
  loadingHome,
  homeError,
  status,
  artSeed,
  activeBrand,
  brandCards,
  loadingBrand,
  onSelectBrand,
  onClearBrand,
  onOpenTitle,
  onOpenSettings,
  onGoEngines,
}: DiscoverViewProps) {
  const [heroIdx, setHeroIdx] = useState(0);
  const [heroPaused, setHeroPaused] = useState(false);
  const [prevHeroBgUrl, setPrevHeroBgUrl] = useState<string | null>(null);
  const activeHeroBgRef = useRef<string | null>(null);

  const heroItems = home?.hero || [];
  const safeIdx = heroItems.length > 0 ? heroIdx % heroItems.length : 0;
  const currentHero = heroItems[safeIdx] || null;
  const heroBgPath = pickBackdropPath(currentHero, artSeed);
  const heroBgUrl = tmdbProxyImg(heroBgPath, 'w1280');
  const heroLogoUrl = tmdbProxyImg(currentHero?.logoPath, 'w500');

  useEffect(() => {
    if (heroBgUrl && activeHeroBgRef.current && activeHeroBgRef.current !== heroBgUrl) {
      setPrevHeroBgUrl(activeHeroBgRef.current);
    }
    if (heroBgUrl) {
      activeHeroBgRef.current = heroBgUrl;
    }
  }, [heroBgUrl]);

  useEffect(() => {
    if (heroItems.length <= 1 || heroPaused || activeBrand) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) setHeroIdx((i) => (i + 1) % heroItems.length);
    }, 9000);
    return () => window.clearInterval(timer);
  }, [heroItems.length, heroPaused, activeBrand]);

  const isEmbedded = (status?.downloadEngine || 'embeddedRqbit') === 'embeddedRqbit';
  const missingEngine =
    status != null && (!status.prowlarrInstalled || (!isEmbedded && !status.qbInstalled));

  // Brand discovery view
  if (activeBrand) {
    return (
      <section className="mx-auto max-w-[1440px] px-5 pt-22 pb-20 sm:px-12">
        <div className="mb-6 flex flex-wrap items-center justify-between gap-3">
          <ZhHeading
            as="h1"
            text={BRAND_LABELS[activeBrand] || activeBrand}
            className="text-2xl font-semibold tracking-tight sm:text-3xl"
          />
          <GlassButton size="sm" material="clear" onClick={onClearBrand}>
            返回首页
          </GlassButton>
        </div>

        {loadingBrand ? (
          <div className="flex items-center justify-center gap-2 rounded-2xl border border-black/10 bg-white py-20 text-sm opacity-70 dark:border-white/10 dark:bg-[#14151a]">
            <Loader2 className="size-4 animate-spin" />
            <span>正在加载...</span>
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-5 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
            {brandCards.map((c) => (
              <MediaCard3D
                key={`${c.kind}:${c.id}`}
                card={c}
                mode="landscape"
                artSeed={artSeed}
                inGrid
                onOpen={(card, bg) => onOpenTitle(card, false, bg)}
              />
            ))}
          </div>
        )}
      </section>
    );
  }

  const notifyGlassResample = () => {
    window.requestAnimationFrame(() => {
      window.dispatchEvent(new Event('resize'));
    });
  };

  const shelves = [
    { id: 'featured', title: '精选推荐', mode: 'landscape' as const, items: home?.featuredLandscape || [] },
    { id: 'brands', title: '按厂牌浏览', mode: 'brands' as const, items: [] },
    {
      id: 'tv',
      title: '热门剧集',
      mode: 'landscape' as const,
      items: (home?.tv || []).filter((c) => c.backdropPath),
    },
    { id: 'movies', title: '高分电影', mode: 'portrait' as const, items: home?.movies || [] },
    { id: 'top', title: '影史高分', mode: 'portrait' as const, items: home?.topRated || [] },
  ];

  return (
    <section className="pb-20">
      {/* Onboarding Banner when TMDB key isn't configured */}
      {status && !status.hasTmdbKey && (
        <div className="mx-auto max-w-[1360px] px-5 pt-22 sm:px-10">
          <div className="flex flex-wrap items-center justify-between gap-4 rounded-3xl border border-black/10 bg-white p-6 shadow-sm dark:border-white/12 dark:bg-[#14151a]">
            <div>
              <div className="text-[15px] font-semibold">
                配置 TMDB API Key 以浏览影视库
              </div>
              <p className="mt-1 text-xs opacity-65">
                也可以直接按 / 搜索片源。
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2.5 overflow-visible">
              {missingEngine && (
                <GlassButton size="sm" material="clear" onClick={onGoEngines}>
                  安装本地引擎
                </GlassButton>
              )}
              <GlassButton
                size="sm"
                material="tinted"
                className="bg-[#ff5e00] text-white"
                onClick={onOpenSettings}
              >
                配置 TMDB Key
              </GlassButton>
            </div>
          </div>
        </div>
      )}

      {/* Full-bleed Apple TV Hero — minimalist layout with icon-only detail button beside carousel */}
      {(currentHero || loadingHome) && (
        <div className="dark relative h-[clamp(520px,76vh,780px)] w-full overflow-hidden bg-black text-white">
          {prevHeroBgUrl && prevHeroBgUrl !== heroBgUrl && (
            <img
              src={prevHeroBgUrl}
              alt=""
              aria-hidden="true"
              className="absolute inset-0 size-full object-cover object-top"
            />
          )}
          {heroBgUrl && (
            <img
              key={heroBgUrl}
              src={heroBgUrl}
              alt={currentHero?.title || ''}
              onLoad={notifyGlassResample}
              className="hero-bg-enter absolute inset-0 size-full object-cover object-top"
            />
          )}

          <div
            className="pointer-events-none absolute inset-0"
            style={{
              background:
                'linear-gradient(to top, rgba(0,0,0,0.92) 0%, rgba(0,0,0,0.58) 26%, rgba(0,0,0,0.14) 56%, rgba(0,0,0,0.22) 78%, rgba(0,0,0,0.54) 100%)',
            }}
          />
          <div
            className="pointer-events-none absolute inset-0"
            style={{
              background:
                'linear-gradient(to right, rgba(0,0,0,0.82) 0%, rgba(0,0,0,0.38) 40%, rgba(0,0,0,0.05) 70%, transparent 100%)',
            }}
          />

          {currentHero && (
            <div className="relative z-10 mx-auto flex h-full max-w-[1440px] flex-col justify-end px-6 pb-12 sm:px-14">
              <div className="flex flex-col justify-between gap-6 lg:flex-row lg:items-end">
                <div
                  key={`${currentHero.kind}:${currentHero.id}`}
                  role="button"
                  tabIndex={0}
                  onClick={() => onOpenTitle(currentHero, false, heroBgPath)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault();
                      onOpenTitle(currentHero, false, heroBgPath);
                    }
                  }}
                  className="view-enter max-w-2xl cursor-pointer space-y-3.5 text-left outline-none"
                >
                  {/* Editorial read-only cinema metadata (single spec mark + dot-separated typography, no faux-button pills) */}
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[13px] font-medium text-white/88 drop-shadow-[0_1px_6px_rgba(0,0,0,0.65)]">
                    <span className="rounded border border-white/30 bg-black/25 px-1.5 py-0.5 text-[11px] font-bold tracking-wide text-white/95">
                      4K UHD
                    </span>
                    <span>{currentHero.kind === 'tv' ? '整季剧集' : '院线电影'}</span>
                    {currentHero.year && (
                      <>
                        <span aria-hidden="true" className="opacity-45">·</span>
                        <span className="tabular-nums">{currentHero.year}</span>
                      </>
                    )}
                    {currentHero.rating > 0 && (
                      <>
                        <span aria-hidden="true" className="opacity-45">·</span>
                        <span className="font-semibold tabular-nums text-white">★ {currentHero.rating.toFixed(1)}</span>
                      </>
                    )}
                    {currentHero.originalTitle && currentHero.originalTitle !== currentHero.title && (
                      <>
                        <span aria-hidden="true" className="opacity-45">·</span>
                        <span className="opacity-80">{currentHero.originalTitle}</span>
                      </>
                    )}
                  </div>

                  {heroLogoUrl ? (
                    <div
                      data-logo-slot=""
                      className="flex h-[clamp(64px,9vw,108px)] items-end"
                    >
                      <img
                        src={heroLogoUrl}
                        alt={currentHero.title}
                        className="max-h-full max-w-[min(440px,78vw)] object-contain object-left-bottom drop-shadow-[0_10px_28px_rgba(0,0,0,0.8)]"
                      />
                    </div>
                  ) : (
                    <ZhHeading
                      as="h1"
                      text={currentHero.title}
                      className="text-4xl font-extrabold tracking-tight text-white drop-shadow sm:text-5xl"
                    />
                  )}

                  {currentHero.overview && (
                    <p className="line-clamp-2 max-w-xl text-sm leading-relaxed text-pretty text-white/82">
                      {currentHero.overview}
                    </p>
                  )}
                </div>

                {/* Right-bottom Hero controls: unified GlassButtonGroup (Detail + Pause) beside 01..06 GlassTabs */}
                <div className="flex shrink-0 items-center gap-2.5 self-start overflow-visible lg:self-end">
                  <GlassButtonGroup
                    material="clear"
                    tint={0.54}
                    size="sm"
                    aria-label="推荐影片控制"
                  >
                    <GlassButtonGroupItem
                      title="详情与剧照"
                      aria-label="详情与剧照"
                      onClick={() => onOpenTitle(currentHero, false, heroBgPath)}
                    >
                      <Info className="size-3.5" strokeWidth={2.25} />
                    </GlassButtonGroupItem>
                    {heroItems.length > 1 && (
                      <>
                        <GlassButtonGroupSeparator />
                        <GlassButtonGroupItem
                          title={heroPaused ? '继续轮播' : '暂停轮播'}
                          aria-label={heroPaused ? '继续轮播' : '暂停轮播'}
                          onClick={() => setHeroPaused((p) => !p)}
                        >
                          {heroPaused ? (
                            <Play className="size-3.5 translate-x-[1px]" strokeWidth={2.25} />
                          ) : (
                            <Pause className="size-3.5" strokeWidth={2.25} />
                          )}
                        </GlassButtonGroupItem>
                      </>
                    )}
                  </GlassButtonGroup>

                  {heroItems.length > 1 && (
                    <GlassTabs
                      aria-label="切换推荐影片"
                      size="sm"
                      value={String(safeIdx)}
                      onValueChange={(v) => setHeroIdx(Number(v))}
                      className="border border-white/16 bg-black/52 backdrop-blur-md [&_button]:text-white/75 [&_button[aria-checked=true]]:text-white"
                      highlightClassName="bg-[#2c303b]"
                      options={heroItems.map((_, i) => ({
                        value: String(i),
                        label: `0${i + 1}`,
                      }))}
                    />
                  )}
                </div>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Shelves cleanly below Hero */}
      <div className="relative z-10 mx-auto max-w-[1440px] space-y-10 px-6 pt-8 sm:px-14">
        {loadingHome && (
          <div className="flex items-center justify-center gap-2 rounded-2xl border border-black/10 bg-white py-16 text-sm opacity-75 dark:border-white/10 dark:bg-[#14151a]">
            <Loader2 className="size-4 animate-spin" />
            <span>正在加载...</span>
          </div>
        )}

        {homeError && (
          <div className="rounded-2xl border border-red-500/30 bg-red-500/10 px-5 py-4 text-sm text-red-500">
            TMDB 加载失败：{homeError}
          </div>
        )}

        {!loadingHome &&
          home?.configured &&
          shelves.map((shelf) => {
            if (shelf.mode === 'brands') {
              return (
                <section key={shelf.id} className="space-y-3.5">
                  <ZhHeading as="h2" text={shelf.title} className="text-lg font-semibold tracking-tight" />
                  {/* Unified interactive glass pill buttons with subtle magnetic spring pull */}
                  <div className="flex flex-wrap gap-2.5">
                    {Object.entries(BRAND_LABELS).map(([k, label]) => (
                      <MagneticPill
                        key={k}
                        maxOffset={4}
                        onClick={() => onSelectBrand(k)}
                        className="lg-pill-btn h-10 px-5"
                      >
                        {label}
                      </MagneticPill>
                    ))}
                  </div>
                </section>
              );
            }

            if (!shelf.items.length) return null;
            return (
              <ShelfRow
                key={shelf.id}
                title={shelf.title}
                mode={shelf.mode}
                items={shelf.items}
                artSeed={artSeed}
                onOpenTitle={(card, bg) => onOpenTitle(card, false, bg)}
              />
            );
          })}
      </div>
    </section>
  );
}

function ShelfRow({
  title,
  mode,
  items,
  artSeed,
  onOpenTitle,
}: {
  title: string;
  mode: 'landscape' | 'portrait';
  items: MediaCard[];
  artSeed: number;
  onOpenTitle: (card: MediaCard, bg: string) => void;
}) {
  const rowRef = useRef<HTMLDivElement>(null);

  const scrollByDir = (dir: -1 | 1) => {
    const el = rowRef.current;
    if (!el) return;
    el.scrollBy({
      left: dir * Math.max(520, el.clientWidth * 0.78),
      behavior: 'smooth',
    });
  };

  return (
    <section className="group/shelf space-y-2">
      <ZhHeading
        as="h2"
        text={title}
        className="text-lg font-semibold tracking-tight text-neutral-900 dark:text-white/95"
      />
      <div className="relative">
        <div className="pointer-events-none absolute top-[40%] left-2 z-20 -translate-y-1/2 opacity-0 transition-opacity duration-200 group-hover/shelf:pointer-events-auto group-hover/shelf:opacity-100">
          <GlassButton
            size="md"
            material="clear"
            aria-label="向左滚动"
            onClick={() => scrollByDir(-1)}
            className="!size-10 !px-0"
          >
            <ChevronLeft className="size-5" strokeWidth={2.25} />
          </GlassButton>
        </div>

        {/* Generous inset padding + negative margin so 3D hover tilt & scale NEVER clip on any edge */}
        <div
          ref={rowRef}
          className="-mx-5 -my-2 flex snap-x snap-proximity gap-4 overflow-x-auto px-5 py-5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          {items.map((item) => (
            <MediaCard3D
              key={`${item.kind}:${item.id}`}
              card={item}
              mode={mode}
              artSeed={artSeed}
              onOpen={onOpenTitle}
            />
          ))}
        </div>

        <div className="pointer-events-none absolute top-[40%] right-2 z-20 -translate-y-1/2 opacity-0 transition-opacity duration-200 group-hover/shelf:pointer-events-auto group-hover/shelf:opacity-100">
          <GlassButton
            size="md"
            material="clear"
            aria-label="向右滚动"
            onClick={() => scrollByDir(1)}
            className="!size-10 !px-0"
          >
            <ChevronRight className="size-5" strokeWidth={2.25} />
          </GlassButton>
        </div>
      </div>
    </section>
  );
}
