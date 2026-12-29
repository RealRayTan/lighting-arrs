import { useCallback, useEffect, useMemo, useState } from 'react';
import { Dialog, DialogBackdrop, DialogContent } from '@ui-sdk/react/dialog';
import { Loader2, Play, Search, User, X } from 'lucide-react';
import { GlassButton, GlassTabs } from '@/components/liquid-glass';
import { MediaCard3D } from '@/components/shared/MediaCard3D';
import { ReleaseList } from '@/components/shared/ReleaseList';
import { ZhHeading } from '@/components/shared/ZhHeading';
import { apiJson, tmdbProxyImg } from '@/lib/api';
import { releaseHasMagnet, sortReleasesPlan2, summarizeEmbeddedProbes } from '@/lib/releases';
import type {
  DiskSummary,
  MediaCard,
  PersonDetail,
  ReleaseItem,
  ReleaseProbe,
  StackSnapshot,
  TitleDetail,
} from '@/lib/types';

export type DetailTarget =
  | { type: 'title'; kind: string; id: number; seed?: MediaCard; autoSearch?: boolean; lockedBackdropPath?: string }
  | { type: 'person'; id: number };

export interface DetailModalProps {
  target: DetailTarget | null;
  status: StackSnapshot | null;
  disk: DiskSummary | null | undefined;
  probeCache: Map<string, ReleaseProbe>;
  grabbedGuids: Set<string>;
  onClose: () => void;
  onSelectTarget: (next: DetailTarget) => void;
  onProbeUpdated: (hash: string, probe: ReleaseProbe) => void;
  onGrabbed: (guid: string) => void;
  onGoDownloads: () => void;
  onRefreshStatus: () => void;
}

export function DetailModal({
  target,
  status,
  disk,
  probeCache,
  grabbedGuids,
  onClose,
  onSelectTarget,
  onProbeUpdated,
  onGrabbed,
  onGoDownloads,
  onRefreshStatus,
}: DetailModalProps) {
  // Keep last non-null target mounted while the dialog plays its 150ms exit fade so content never collapses mid-close (zero CLS).
  const [lastTarget, setLastTarget] = useState<DetailTarget | null>(target);
  if (target !== null && target !== lastTarget) {
    setLastTarget(target);
  }
  const activeTarget = target ?? lastTarget;

  const [titleDetail, setTitleDetail] = useState<TitleDetail | null>(null);
  const [personDetail, setPersonDetail] = useState<PersonDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [query, setQuery] = useState('');
  const [selectedSeason, setSelectedSeason] = useState<string>('');
  const [releases, setReleases] = useState<ReleaseItem[]>([]);
  const [searching, setSearching] = useState(false);
  const [probeSummary, setProbeSummary] = useState('');
  const [speedSort, setSpeedSort] = useState(true);
  const [magnetOnly, setMagnetOnly] = useState(false);
  const [hideDts, setHideDts] = useState(false);

  const runSearch = useCallback(
    async (q: string, isTv: boolean, forceRefresh = false) => {
      const clean = q.trim();
      if (!clean) return;
      setSearching(true);
      const t0 = performance.now();
      try {
        const catParam = isTv ? 'all' : 'movie';
        const refreshParam = forceRefresh ? '&refresh=1' : '';
        const items = await apiJson<ReleaseItem[]>(
          `/api/search?q=${encodeURIComponent(clean)}&category=${catParam}${refreshParam}`,
        );
        setReleases(items);
        setProbeSummary(summarizeEmbeddedProbes(items, probeCache, performance.now() - t0));
        onRefreshStatus();
      } catch (e) {
        setReleases([]);
        setProbeSummary(`搜索失败：${(e as Error).message}`);
      } finally {
        setSearching(false);
      }
    },
    [probeCache, onRefreshStatus],
  );

  useEffect(() => {
    if (!target) return;
    let cancelled = false;
    setError(null);
    setReleases([]);
    setProbeSummary('');
    setSpeedSort(true);
    setMagnetOnly(false);
    setHideDts(false);

    if (target.type === 'person') {
      setTitleDetail(null);
      setPersonDetail(null);
      setLoading(true);
      apiJson<PersonDetail>(`/api/tmdb/person/${target.id}`)
        .then((p) => {
          if (!cancelled) setPersonDetail(p);
        })
        .catch((e) => {
          if (!cancelled) setError((e as Error).message);
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
      return () => {
        cancelled = true;
      };
    }

    setPersonDetail(null);
    setTitleDetail(target.seed ? { ...target.seed } : null);
    setLoading(true);
    apiJson<TitleDetail>(`/api/tmdb/title/${target.kind}/${target.id}`)
      .then((d) => {
        if (cancelled) return;
        setTitleDetail(d);
        const isTv = d.kind === 'tv';
        const firstSeasonNum =
          isTv && d.seasons && d.seasons.length > 0 ? d.seasons[0].seasonNumber : 1;
        const firstCode = `S${String(firstSeasonNum).padStart(2, '0')}`;
        const defaultQ = isTv
          ? `${d.originalTitle || d.title} ${firstCode}`
          : `${d.originalTitle || d.title} ${d.year || ''}`.trim();
        setQuery(defaultQ);
        setSelectedSeason(isTv ? defaultQ : '');
        if (target.autoSearch) {
          runSearch(defaultQ, isTv, false);
        }
      })
      .catch((e) => {
        if (!cancelled) setError((e as Error).message);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [target, runSearch]);

  const filteredReleases = useMemo(() => {
    return sortReleasesPlan2(
      releases.filter((r) => {
        if (magnetOnly && !releaseHasMagnet(r)) return false;
        if (hideDts && r.badges?.pureDts) return false;
        return true;
      }),
      speedSort,
      probeCache,
    );
  }, [releases, magnetOnly, hideDts, speedSort, probeCache]);

  const isTv = titleDetail?.kind === 'tv';
  const activeBgPath =
    (activeTarget?.type === 'title' ? activeTarget.lockedBackdropPath : '') || titleDetail?.backdropPath || '';
  const heroBgUrl = tmdbProxyImg(activeBgPath, 'w1280');
  const logoUrl = tmdbProxyImg(titleDetail?.logoPath, 'w500');

  const castList = useMemo(() => {
    if (!titleDetail) return [];
    const arr = [];
    if (titleDetail.director) arr.push({ ...titleDetail.director, character: '导演' });
    if (titleDetail.cast) arr.push(...titleDetail.cast);
    return arr;
  }, [titleDetail]);

  const seasonOptions = useMemo(() => {
    if (!titleDetail || !isTv || !titleDetail.seasons?.length) return [];
    const base = titleDetail.originalTitle || titleDetail.title;
    return [
      ...titleDetail.seasons.map((s) => {
        const code = `S${String(s.seasonNumber).padStart(2, '0')}`;
        return { value: `${base} ${code}`, label: `第 ${s.seasonNumber} 季 (${code})` };
      }),
      { value: `${base} Complete`, label: '全季合集' },
    ];
  }, [titleDetail, isTv]);

  return (
    <Dialog open={target !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogBackdrop
        data-glass-skip=""
        className="fixed inset-0 z-50 m-0 size-auto border-0 bg-black/62 p-0 overscroll-contain transition-opacity duration-200 ease-out data-[ending-style]:opacity-0 data-[ending-style]:duration-150 data-[starting-style]:opacity-0"
      />
      <DialogContent
        data-glass-skip=""
        data-detail-surface=""
        onKeyDown={(event) => {
          if (event.metaKey && event.key === '.') {
            event.preventDefault();
            onClose();
          }
        }}
        className="fixed inset-0 z-50 m-auto h-fit max-h-[calc(100dvh-32px)] w-[min(980px,calc(100vw-24px))] overflow-hidden rounded-[28px] bg-[#f7f8fa] text-neutral-900 shadow-[0_32px_80px_rgba(0,0,0,0.42)] ring-1 ring-black/10 outline-none overscroll-contain [transition:opacity_.2s_ease-out,scale_.36s_var(--spring-drawer-in)] data-[starting-style]:scale-[0.96] data-[starting-style]:opacity-0 data-[ending-style]:scale-[0.98] data-[ending-style]:opacity-0 data-[ending-style]:duration-150 motion-reduce:scale-100! dark:bg-[#0e0f13] dark:text-[#f5f5f7] dark:shadow-[0_32px_90px_rgba(0,0,0,0.85)] dark:ring-white/12"
      >
        <div className="relative max-h-[calc(100dvh-32px)] overflow-y-auto overscroll-contain [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          {/* Concentric top-right Clear Glass Close Button: r=18 + inset=10 == modal radius 28px */}
          <div className="absolute top-2.5 right-2.5 z-30">
            <GlassButton
              size="sm"
              material="clear"
              tint={0.58}
              aria-label="关闭详情"
              onClick={onClose}
              className="!size-9 !px-0"
            >
              <X className="size-4" strokeWidth={2.25} />
            </GlassButton>
          </div>

          {error && (
            <div className="p-10 text-center text-sm text-red-500">加载失败：{error}</div>
          )}

          {loading && !titleDetail && !personDetail && !error && (
            <div className="flex items-center justify-center gap-2 py-24 text-sm opacity-70">
              <Loader2 className="size-4 animate-spin" />
              <span>正在载入详情...</span>
            </div>
          )}

          {/* PERSON DETAIL */}
          {activeTarget?.type === 'person' && personDetail && (
            <div className="w-full">
              <div className="dark relative flex min-h-[260px] w-full items-end overflow-hidden bg-neutral-900 p-6 sm:p-8">
                {personDetail.knownFor?.[0]?.backdropPath && (
                  <img
                    src={tmdbProxyImg(personDetail.knownFor[0].backdropPath, 'w1280') || ''}
                    alt=""
                    className="absolute inset-0 size-full object-cover object-top opacity-75"
                  />
                )}
                <div
                  className="pointer-events-none absolute inset-0"
                  style={{
                    background:
                      'linear-gradient(to top, rgba(0,0,0,0.88) 0%, rgba(0,0,0,0.45) 55%, rgba(0,0,0,0.18) 100%)',
                  }}
                />
                <div className="relative z-10 flex flex-wrap items-end gap-5 text-white">
                  {personDetail.profilePath && (
                    <img
                      src={tmdbProxyImg(personDetail.profilePath, 'w342') || ''}
                      alt={personDetail.name}
                      className="aspect-[2/3] w-24 rounded-xl border border-white/20 object-cover shadow-2xl sm:w-28"
                    />
                  )}
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-semibold tracking-widest uppercase opacity-65">
                      {personDetail.department || 'FILMOGRAPHY'}
                    </div>
                    <ZhHeading as="h2" text={personDetail.name} className="text-2xl font-bold sm:text-3xl" />
                    <div className="text-xs tabular-nums opacity-75">
                      {[personDetail.birthday ? `生于 ${personDetail.birthday}` : '', personDetail.placeOfBirth || '']
                        .filter(Boolean)
                        .join(' · ')}
                    </div>
                  </div>
                </div>
              </div>

              <div className="space-y-6 p-6 sm:p-8">
                {personDetail.biography && (
                  <p className="zh-prose-justify text-sm leading-relaxed opacity-80">
                    {personDetail.biography.slice(0, 420)}
                    {personDetail.biography.length > 420 ? '…' : ''}
                  </p>
                )}
                <div className="space-y-3">
                  <ZhHeading as="h3" text="代表作品" className="text-base font-semibold" />
                  <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4">
                    {(personDetail.knownFor || []).map((c) => (
                      <MediaCard3D
                        key={`${c.kind}:${c.id}`}
                        card={c}
                        mode="portrait"
                        inGrid
                        onOpen={(card, bg) =>
                          onSelectTarget({
                            type: 'title',
                            kind: card.kind,
                            id: card.id,
                            seed: card,
                            lockedBackdropPath: bg,
                          })
                        }
                      />
                    ))}
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* TITLE DETAIL */}
          {activeTarget?.type === 'title' && titleDetail && (
            <div className="w-full">
              <div className="dark relative flex min-h-[320px] w-full items-end overflow-hidden bg-neutral-950 p-6 pr-16 sm:p-8 sm:pr-20">
                {heroBgUrl && (
                  <img
                    src={heroBgUrl}
                    alt={titleDetail.title}
                    className="absolute inset-0 size-full object-cover object-top"
                  />
                )}
                <div
                  className="pointer-events-none absolute inset-0"
                  style={{
                    background:
                      'linear-gradient(to top, rgba(0,0,0,0.88) 0%, rgba(0,0,0,0.48) 48%, rgba(0,0,0,0.16) 100%)',
                  }}
                />
                <div
                  className="pointer-events-none absolute inset-0"
                  style={{
                    background:
                      'linear-gradient(to right, rgba(0,0,0,0.72) 0%, rgba(0,0,0,0.25) 48%, transparent 100%)',
                  }}
                />
                <div className="relative z-10 w-full space-y-2.5 text-white">
                  {logoUrl ? (
                    <div data-logo-slot="" className="flex h-20 items-end">
                      <img
                        src={logoUrl}
                        alt={titleDetail.title}
                        className="max-h-full max-w-[340px] object-contain object-left-bottom drop-shadow-[0_8px_22px_rgba(0,0,0,0.8)]"
                      />
                    </div>
                  ) : (
                    <ZhHeading as="h2" text={titleDetail.title} className="text-3xl font-bold leading-tight" />
                  )}
                  {titleDetail.originalTitle && titleDetail.originalTitle !== titleDetail.title && (
                    <div className="text-xs opacity-75">
                      {titleDetail.title} · {titleDetail.originalTitle}
                    </div>
                  )}
                  <div className="flex flex-wrap items-center gap-2 text-xs tabular-nums text-white/80">
                    <span className="rounded border border-white/30 px-1.5 py-0.5 text-[11px] font-bold">
                      4K UHD
                    </span>
                    <span className="font-semibold text-white">
                      ★ {(titleDetail.rating || 0).toFixed(1)}
                    </span>
                    {titleDetail.year && <span>· {titleDetail.year}</span>}
                    {titleDetail.runtime ? <span>· {titleDetail.runtime} 分钟</span> : null}
                    {(titleDetail.genres || []).slice(0, 3).map((g) => (
                      <span key={g}>· {g}</span>
                    ))}
                    {titleDetail.trailerKey && (
                      <GlassButton asChild size="sm" material="clear">
                        <a
                          href={`https://www.youtube.com/watch?v=${titleDetail.trailerKey}`}
                          target="_blank"
                          rel="noreferrer"
                        >
                          <Play className="size-3.5 translate-x-[0.5px]" />
                          预告片
                        </a>
                      </GlassButton>
                    )}
                  </div>
                </div>
              </div>

              <div className="space-y-6 p-6 sm:p-8">
                {titleDetail.overview && (
                  <p className="zh-prose-justify text-sm leading-relaxed opacity-85">
                    {titleDetail.overview}
                  </p>
                )}

                {/* Cast horizontal pills — unified .lg-pill-btn */}
                {castList.length > 0 && (
                  <div className="space-y-2.5">
                    <ZhHeading as="h3" text="主创与演职员" className="text-sm font-semibold" />
                    <div className="-mx-2 flex gap-2.5 overflow-x-auto px-2 py-1 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
                      {castList.map((p) => (
                        <button
                          key={`${p.id}-${p.character}`}
                          type="button"
                          onClick={() => onSelectTarget({ type: 'person', id: p.id })}
                          className="lg-pill-btn shrink-0 !justify-start py-1 pr-4 pl-1.5"
                        >
                          {p.profilePath ? (
                            <img
                              src={tmdbProxyImg(p.profilePath, 'w185') || ''}
                              alt={p.name}
                              width={32}
                              height={32}
                              className="size-8 shrink-0 rounded-full object-cover"
                            />
                          ) : (
                            <span className="grid size-8 shrink-0 place-items-center rounded-full bg-black/8 dark:bg-white/10">
                              <User className="size-4 opacity-65" />
                            </span>
                          )}
                          <div className="text-left">
                            <div className="text-xs font-semibold leading-snug">{p.name}</div>
                            <div className="text-[11px] leading-snug opacity-60">{p.character}</div>
                          </div>
                        </button>
                      ))}
                    </div>
                  </div>
                )}

                {/* Embedded Release Search (clean: no redundant heading or directory label) */}
                <div className="space-y-3">
                  {/* Dynamic Season GlassTabs (overflow-visible!) */}
                  {seasonOptions.length > 0 && (
                    <div className="flex flex-wrap gap-2 overflow-visible">
                      <GlassTabs
                        aria-label="选择剧集分季"
                        size="sm"
                        value={selectedSeason}
                        onValueChange={(nextQ) => {
                          setSelectedSeason(nextQ);
                          setQuery(nextQ);
                          runSearch(nextQ, true, false);
                        }}
                        highlightClassName="bg-white shadow-sm dark:bg-[#2a2d36]"
                        options={seasonOptions.slice(0, 7)}
                      />
                    </div>
                  )}

                  <form
                    onSubmit={(ev) => {
                      ev.preventDefault();
                      runSearch(query, isTv, true);
                    }}
                    className="flex flex-wrap items-center gap-2.5 overflow-visible"
                  >
                    <input
                      type="search"
                      value={query}
                      onChange={(e) => setQuery(e.target.value)}
                      placeholder="输入英文原名、年份或规格"
                      className="h-10 min-w-[220px] flex-1 rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/15 dark:bg-white/[0.06] dark:focus:border-white/45"
                    />
                    <GlassButton
                      type="submit"
                      size="md"
                      material="tinted"
                      className="bg-[#ff5e00] text-white"
                      icon={<Search className="size-4" />}
                      iconPosition="start"
                    >
                      搜索
                    </GlassButton>
                  </form>

                  {releases.length > 0 && (
                    <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                      <div className="flex flex-wrap gap-2">
                        {[
                          { label: '速度优先', on: speedSort, toggle: () => setSpeedSort((v) => !v) },
                          { label: '仅磁力', on: magnetOnly, toggle: () => setMagnetOnly((v) => !v) },
                          { label: '隐藏纯 DTS', on: hideDts, toggle: () => setHideDts((v) => !v) },
                        ].map((f) => (
                          <button
                            key={f.label}
                            type="button"
                            data-active={f.on ? 'true' : 'false'}
                            onClick={f.toggle}
                            className="lg-pill-btn h-8 px-3.5 !text-xs"
                          >
                            {f.label}
                          </button>
                        ))}
                      </div>
                      <span className="opacity-55 tabular-nums">
                        共 {releases.length} 项 · 显示 {filteredReleases.length} 项
                        {probeSummary ? ` · ${probeSummary}` : ''}
                      </span>
                    </div>
                  )}

                  {releases.length === 0 && !searching ? (
                    <div className="rounded-2xl border border-dashed border-black/15 px-5 py-9 text-center text-xs text-balance opacity-60 dark:border-white/15">
                      点击搜索查找片源
                    </div>
                  ) : (
                    <ReleaseList
                      items={filteredReleases}
                      loading={searching}
                      loadingQuery={query}
                      forcedCategory={isTv ? 'tv' : 'movies'}
                      status={status}
                      disk={disk}
                      probeCache={probeCache}
                      grabbedGuids={grabbedGuids}
                      onProbeUpdated={onProbeUpdated}
                      onGrabbed={onGrabbed}
                      onGoDownloads={() => {
                        onClose();
                        onGoDownloads();
                      }}
                      onRefreshStatus={onRefreshStatus}
                    />
                  )}
                </div>
              </div>
            </div>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
