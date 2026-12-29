import { useState } from 'react';
import { ArrowRight, Download, Loader2, Radar } from 'lucide-react';
import { GlassActionButton, GlassButton } from '@/components/liquid-glass';
import { toast } from '@/components/liquid-glass/glass-toast';
import { apiJson, isProwlarrRunning } from '@/lib/api';
import { fmtBytes } from '@/lib/format';
import {
  getTargetDiskInfo,
  isDiskTightForRelease,
  releaseHasMagnet,
  releaseHasTorrent,
  releaseProbeFor,
  releaseProbeHash,
} from '@/lib/releases';
import type { DiskSummary, ReleaseItem, ReleaseProbe, StackSnapshot } from '@/lib/types';

export interface ReleaseListProps {
  items: ReleaseItem[];
  loading: boolean;
  loadingQuery?: string;
  forcedCategory?: 'movies' | 'tv' | null;
  status: StackSnapshot | null;
  disk: DiskSummary | null | undefined;
  probeCache: Map<string, ReleaseProbe>;
  grabbedGuids: Set<string>;
  onProbeUpdated: (hash: string, probe: ReleaseProbe) => void;
  onGrabbed: (guid: string) => void;
  onGoDownloads: () => void;
  onRefreshStatus: () => void;
}

export function ReleaseList({
  items,
  loading,
  loadingQuery,
  forcedCategory = null,
  status,
  disk,
  probeCache,
  grabbedGuids,
  onProbeUpdated,
  onGrabbed,
  onGoDownloads,
  onRefreshStatus,
}: ReleaseListProps) {
  const [probingHashes, setProbingHashes] = useState<Set<string>>(() => new Set());

  if (loading) {
    const statusMsg = isProwlarrRunning(status)
      ? `正在搜索「${loadingQuery || ''}」...`
      : `正在启动索引器并搜索「${loadingQuery || ''}」...`;
    const widths = ['w-3/4', 'w-3/5', 'w-1/2', 'w-2/3', 'w-3/5'];
    return (
      <div className="space-y-2.5">
        <div className="flex items-center gap-2 px-1 text-xs text-neutral-500 dark:text-white/65">
          <Loader2 className="size-3.5 animate-spin" />
          <span>{statusMsg}</span>
        </div>
        <div className="overflow-hidden rounded-2xl border border-black/10 bg-white dark:border-white/10 dark:bg-[#14151a]">
          {widths.map((w, i) => (
            <div
              key={i}
              className={`grid grid-cols-1 items-center gap-3 px-5 py-4 sm:grid-cols-[minmax(0,1fr)_148px_108px] ${
                i > 0 ? 'border-t border-black/[0.05] dark:border-white/[0.06]' : ''
              }`}
            >
              <div className="min-w-0 space-y-2">
                <div className={`h-4 ${w} animate-pulse rounded bg-black/10 dark:bg-white/10`} />
                <div className="flex gap-2">
                  <div className="h-5 w-16 animate-pulse rounded-md bg-black/8 dark:bg-white/8" />
                  <div className="h-5 w-24 animate-pulse rounded-md bg-black/8 dark:bg-white/8" />
                  <div className="h-5 w-14 animate-pulse rounded-md bg-black/8 dark:bg-white/8" />
                </div>
              </div>
              <div className="hidden flex-col items-end gap-1.5 sm:flex">
                <div className="h-3.5 w-16 animate-pulse rounded bg-black/10 dark:bg-white/10" />
                <div className="h-3.5 w-20 animate-pulse rounded bg-black/8 dark:bg-white/8" />
              </div>
              <div className="h-8 w-24 animate-pulse rounded-full bg-black/10 sm:ml-auto dark:bg-white/10" />
            </div>
          ))}
        </div>
      </div>
    );
  }

  if (!items.length) {
    return (
      <div className="rounded-2xl border border-dashed border-black/15 bg-black/[0.02] px-6 py-11 text-center text-sm text-balance text-neutral-500 dark:border-white/15 dark:bg-[#14151a] dark:text-white/55">
        未找到匹配的片源，可尝试放宽筛选条件或精简片名重试。
      </div>
    );
  }

  const runProbe = async (hash: string) => {
    setProbingHashes((prev) => new Set(prev).add(hash));
    try {
      const resp = await apiJson<{ results?: Record<string, ReleaseProbe> }>('/api/search/probe', {
        method: 'POST',
        body: JSON.stringify({ hashes: [hash], peerProbeHashes: [hash] }),
      });
      const hit = resp?.results?.[hash];
      if (hit) {
        onProbeUpdated(hash, hit);
        toast.success(
          hit.cnIpv6Peers && hit.cnIpv6Peers > 0
            ? `发现 ${hit.cnIpv6Peers} 个国内 IPv6 节点（实时 ${hit.liveSeeders} 活种）`
            : `探测完成：实时 ${hit.liveSeeders} 活种（国内 IPv6: 0）`,
        );
      }
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setProbingHashes((prev) => {
        const next = new Set(prev);
        next.delete(hash);
        return next;
      });
    }
  };

  const grabRelease = async (rel: ReleaseItem, cat: 'movies' | 'tv') => {
    if (isDiskTightForRelease(rel.sizeBytes, cat, disk)) {
      const vol = getTargetDiskInfo(disk, cat);
      toast.warning(
        `磁盘余量预警：片源 ${fmtBytes(rel.sizeBytes)}，分区 ${vol?.root || ''} 仅剩 ${fmtBytes(vol?.freeBytes || 0)}，仍继续推送。`,
      );
    }
    const url = rel.magnetUrl || rel.downloadUrl || '';
    const res = await apiJson<{ message?: string }>('/api/qb/grab', {
      method: 'POST',
      body: JSON.stringify({ url, title: rel.title, category: cat }),
    });
    onGrabbed(rel.guid);
    toast.success(res.message || '已推送至下载引擎');
    onRefreshStatus();
  };

  return (
    <div className="overflow-hidden rounded-2xl border border-black/10 bg-white dark:border-white/10 dark:bg-[#14151a]">
      {items.map((r, idx) => {
        const b = r.badges || {};
        const grabbed = grabbedGuids.has(r.guid);
        const targetCat: 'movies' | 'tv' = forcedCategory || (r.isTv ? 'tv' : 'movies');
        const diskTight = isDiskTightForRelease(r.sizeBytes, targetCat, disk);
        const probeHash = releaseProbeHash(r);
        const probe = releaseProbeFor(r, probeCache);
        const isTopPick =
          idx === 0 &&
          probe?.speedTier !== 'dead' &&
          !b.russianDubOnly &&
          (b.resolution === '4K' || b.remux);

        const resLabel =
          b.resolution && b.remux
            ? `${b.resolution} REMUX`
            : b.resolution || (b.remux ? 'REMUX' : '');
        const audioLabel = b.truehd
          ? `TrueHD${b.atmos ? ' Atmos' : ''}`
          : b.ddp
            ? `DD+${b.atmos ? ' Atmos' : ''}`
            : '';

        const hasMag = releaseHasMagnet(r);
        const hasTor = releaseHasTorrent(r);
        const protoLabel = hasMag && hasTor ? 'Magnet / Torrent' : hasMag ? 'Magnet' : 'Torrent';

        const displaySeeders = probe && probe.trackersResponded > 0 ? probe.liveSeeders : r.seeders;
        const seederDotCls =
          probe?.speedTier === 'dead'
            ? 'bg-[#ff453a]'
            : displaySeeders < 20
              ? 'bg-[#ff9f0a]'
              : 'bg-[#30d158]';

        const probeBadgeCls =
          probe?.speedTier === 'blazing'
            ? 'border-emerald-500/40 bg-emerald-500/18 text-emerald-600 dark:text-[#5ef284] font-semibold'
            : probe?.speedTier === 'fast'
              ? 'border-emerald-500/25 bg-emerald-500/10 text-emerald-600 dark:text-[#30d158]'
              : probe?.speedTier === 'slow'
                ? 'border-amber-500/35 bg-amber-500/14 text-amber-600 dark:text-[#ff9f0a]'
                : probe?.speedTier === 'dead'
                  ? 'border-red-500/35 bg-red-500/14 text-red-600 dark:text-[#ff453a]'
                  : 'border-black/12 bg-black/5 text-neutral-600 dark:border-white/14 dark:bg-white/7 dark:text-white/70';

        const isProbing = probeHash ? probingHashes.has(probeHash) : false;
        const specParts: Array<{ text: string; tone?: 'hdr' | 'strong' | 'muted' }> = [];
        if (resLabel) specParts.push({ text: resLabel, tone: 'strong' });
        if (b.dolbyVision || b.hdr) {
          specParts.push({ text: b.dolbyVision ? 'Dolby Vision' : 'HDR', tone: 'hdr' });
        }
        if (audioLabel) specParts.push({ text: audioLabel });
        specParts.push({ text: protoLabel, tone: 'muted' });
        if (r.indexer) specParts.push({ text: r.indexer, tone: 'muted' });

        return (
          <article
            key={r.guid || `${r.title}-${idx}`}
            className={`grid grid-cols-1 items-center gap-3 px-5 py-4 transition-colors sm:grid-cols-[minmax(0,1fr)_148px_auto] ${
              idx > 0 ? 'border-t border-black/[0.05] dark:border-white/[0.06]' : ''
            } ${
              isTopPick
                ? 'bg-gradient-to-r from-emerald-500/[0.09] via-transparent to-transparent'
                : 'hover:bg-black/[0.025] dark:hover:bg-white/[0.03]'
            }`}
          >
            <div className="min-w-0 space-y-2">
              <div className="[overflow-wrap:anywhere] text-[13.5px] font-medium leading-snug text-pretty text-neutral-900 dark:text-white/95">
                {r.title}
              </div>
              <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-xs">
                {/* Tier 1: Framed high-signal decision badges only */}
                {isTopPick && (
                  <span className="rounded-md border border-emerald-500/30 bg-emerald-500/15 px-2 py-0.5 text-[11.5px] font-semibold text-emerald-600 dark:text-[#30d158]">
                    推荐
                  </span>
                )}
                {probe && probe.speedTier && probe.speedTier !== 'unknown' && (
                  <span className={`rounded-md border px-2 py-0.5 text-[11.5px] ${probeBadgeCls}`}>
                    {probe.speedLabel}
                  </span>
                )}
                {(b.multiIndexerCount || 0) >= 2 && (
                  <span className="rounded-md border border-sky-400/30 bg-sky-500/12 px-2 py-0.5 text-[11.5px] text-sky-600 dark:text-sky-300">
                    {b.multiIndexerCount} 站
                  </span>
                )}
                {b.russianDubOnly && (
                  <span className="rounded-md border border-amber-500/35 bg-amber-500/14 px-2 py-0.5 text-[11.5px] text-amber-600 dark:text-[#ff9f0a]">
                    可能无英语原声
                  </span>
                )}
                {b.pureDts && (
                  <span className="rounded-md border border-red-500/30 bg-red-500/12 px-2 py-0.5 text-[11.5px] text-red-600 dark:text-[#ff453a]">
                    纯 DTS
                  </span>
                )}
                {diskTight && (
                  <span className="rounded-md border border-red-500/35 bg-red-500/15 px-2 py-0.5 text-[11.5px] text-red-600 dark:text-[#ff453a]">
                    磁盘余量不足
                  </span>
                )}

                {/* Tier 2: Unboxed dot-separated technical specs for cleaner visual gray */}
                <span className="inline-flex flex-wrap items-center gap-x-1.5 gap-y-0.5 leading-snug text-neutral-600 dark:text-white/70">
                  {specParts.map((part, pIdx) => (
                    <span key={`${part.text}-${pIdx}`} className="inline-flex items-center gap-1.5">
                      {pIdx > 0 && (
                        <span aria-hidden="true" className="text-neutral-300 dark:text-white/25">
                          ·
                        </span>
                      )}
                      <span
                        className={
                          part.tone === 'hdr'
                            ? 'font-medium text-amber-700 dark:text-[#ffd60a]'
                            : part.tone === 'strong'
                              ? 'font-semibold text-neutral-800 dark:text-white/90'
                              : part.tone === 'muted'
                                ? 'text-neutral-400 dark:text-white/45'
                                : ''
                        }
                      >
                        {part.text}
                      </span>
                    </span>
                  ))}
                </span>

                {probeHash && !probe?.peerProbed && (
                  <button
                    type="button"
                    disabled={isProbing}
                    aria-busy={isProbing}
                    aria-label={isProbing ? '正在探测节点' : '探测实时节点'}
                    onClick={() => runProbe(probeHash)}
                    className="inline-flex h-5.5 min-w-[3.75rem] items-center justify-center gap-1 rounded-md border border-black/12 bg-black/[0.04] px-2 text-[11px] font-medium whitespace-nowrap text-neutral-600 transition-colors hover:bg-black/10 disabled:opacity-65 dark:border-white/15 dark:bg-white/6 dark:text-white/70 dark:hover:bg-white/15 dark:hover:text-white"
                  >
                    {isProbing ? (
                      <Loader2 className="size-3 animate-spin" />
                    ) : (
                      <>
                        <Radar className="size-3" />
                        <span>探针</span>
                      </>
                    )}
                  </button>
                )}
              </div>
            </div>

            <div className="flex items-center justify-between gap-2 text-xs tabular-nums sm:flex-col sm:items-end sm:gap-1">
              <span className="font-semibold text-neutral-900 dark:text-white">
                {fmtBytes(r.sizeBytes)}
              </span>
              <span className="inline-flex items-center gap-1.5 text-neutral-500 dark:text-white/65">
                <span className={`size-1.5 rounded-full ${seederDotCls}`} />
                {probe && probe.trackersResponded > 0
                  ? `实时 ${displaySeeders} 活种`
                  : `${displaySeeders} 做种`}
              </span>
            </div>

            <div className="flex items-center justify-start overflow-visible sm:justify-end">
              {grabbed ? (
                <GlassButton
                  size="sm"
                  material="clear"
                  icon={<ArrowRight className="size-3.5" />}
                  onClick={onGoDownloads}
                >
                  看队列
                </GlassButton>
              ) : isTopPick ? (
                <GlassActionButton
                  size="sm"
                  material="tinted"
                  className="bg-[#ff5e00] text-white"
                  pendingLabel="推送中"
                  successLabel="已入队列"
                  icon={<Download className="size-3.5" />}
                  onAction={() => grabRelease(r, targetCat)}
                >
                  {targetCat === 'tv' ? '下到剧集' : '下到电影'}
                </GlassActionButton>
              ) : (
                <GlassButton
                  size="sm"
                  material="tinted"
                  className="bg-neutral-900 text-white dark:bg-[#2a2d36] dark:text-white"
                  onClick={() =>
                    grabRelease(r, targetCat).catch((e) => toast.error((e as Error).message))
                  }
                >
                  {targetCat === 'tv' ? '下到剧集' : '下到电影'}
                </GlassButton>
              )}
            </div>
          </article>
        );
      })}
    </div>
  );
}
