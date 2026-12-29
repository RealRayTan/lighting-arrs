import { useCallback, useEffect, useMemo, useState } from 'react';
import { Check, ChevronDown, Search } from 'lucide-react';
import { GlassButton, GlassTabs } from '@/components/liquid-glass';
import {
  GlassDropdownMenu,
  GlassDropdownMenuContent,
  GlassDropdownMenuItem,
  GlassDropdownMenuTrigger,
} from '@/components/liquid-glass/glass-dropdown-menu';
import { ReleaseList } from '@/components/shared/ReleaseList';
import { ZhHeading } from '@/components/shared/ZhHeading';
import { apiJson } from '@/lib/api';
import { releaseHasMagnet, sortReleasesPlan2, summarizeEmbeddedProbes } from '@/lib/releases';
import type {
  DirectCategory,
  DiskSummary,
  ReleaseItem,
  ReleaseProbe,
  StackSnapshot,
} from '@/lib/types';

export interface SearchViewProps {
  initialQuery: string;
  initialQuerySeq: number;
  status: StackSnapshot | null;
  disk: DiskSummary | null | undefined;
  probeCache: Map<string, ReleaseProbe>;
  grabbedGuids: Set<string>;
  onProbeUpdated: (hash: string, probe: ReleaseProbe) => void;
  onGrabbed: (guid: string) => void;
  onGoDownloads: () => void;
  onRefreshStatus: () => void;
}

export function SearchView({
  initialQuery,
  initialQuerySeq,
  status,
  disk,
  probeCache,
  grabbedGuids,
  onProbeUpdated,
  onGrabbed,
  onGoDownloads,
  onRefreshStatus,
}: SearchViewProps) {
  const [query, setQuery] = useState(initialQuery);
  const [cat, setCat] = useState<DirectCategory>('all');
  const [results, setResults] = useState<ReleaseItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [probeStatusText, setProbeStatusText] = useState('');
  const [error, setError] = useState<string | null>(null);

  const [speedSort, setSpeedSort] = useState(true);
  const [magnetOnly, setMagnetOnly] = useState(false);
  const [only4k, setOnly4k] = useState(false);
  const [hideDts, setHideDts] = useState(false);
  const [indexer, setIndexer] = useState('');

  const runSearch = useCallback(
    async (qInput: string, category: DirectCategory, forceRefresh = false) => {
      const q = qInput.trim();
      if (!q) return;
      setLoading(true);
      setError(null);
      const t0 = performance.now();
      try {
        const refreshParam = forceRefresh ? '&refresh=1' : '';
        const items = await apiJson<ReleaseItem[]>(
          `/api/search?q=${encodeURIComponent(q)}&category=${category}${refreshParam}`,
        );
        setResults(items);
        setIndexer('');
        setProbeStatusText(summarizeEmbeddedProbes(items, probeCache, performance.now() - t0));
        onRefreshStatus();
      } catch (e) {
        setError((e as Error).message);
        setResults([]);
        setProbeStatusText('搜索出错');
      } finally {
        setLoading(false);
      }
    },
    [probeCache, onRefreshStatus],
  );

  useEffect(() => {
    if (initialQuerySeq > 0 && initialQuery.trim()) {
      setQuery(initialQuery);
      runSearch(initialQuery, cat, false);
    }
  }, [initialQuerySeq, initialQuery, cat, runSearch]);

  const indexers = useMemo(() => {
    const counts = new Map<string, number>();
    for (const r of results) {
      const raw = r.indexer || 'Prowlarr';
      for (const part of raw.split(' + ')) {
        const name = part.trim();
        if (!name || /^\+\d+\s*站$/.test(name)) continue;
        counts.set(name, (counts.get(name) || 0) + 1);
      }
    }
    return Array.from(counts.entries()).sort((a, b) => b[1] - a[1]);
  }, [results]);

  const filtered = useMemo(() => {
    return sortReleasesPlan2(
      results.filter((r) => {
        if (magnetOnly && !releaseHasMagnet(r)) return false;
        if (only4k && r.badges?.resolution !== '4K') return false;
        if (hideDts && r.badges?.pureDts) return false;
        if (indexer && !(r.indexer || 'Prowlarr').includes(indexer)) return false;
        return true;
      }),
      speedSort,
      probeCache,
    );
  }, [results, magnetOnly, only4k, hideDts, indexer, speedSort, probeCache]);

  const metaText = useMemo(() => {
    if (!results.length) {
      return probeStatusText || '首次搜索时自动启动 Prowlarr';
    }
    const magCount = results.filter(releaseHasMagnet).length;
    const torOnly = results.length - magCount;
    return `共 ${results.length} 项 (${magCount} 磁力 / ${torOnly} 种子) · 显示 ${filtered.length} 项${
      probeStatusText ? ` · ${probeStatusText}` : ''
    }`;
  }, [results, filtered.length, probeStatusText]);

  return (
    <section className="mx-auto max-w-[1240px] space-y-5 px-5 pt-22 pb-20 sm:px-8">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <ZhHeading as="h1" text="片源搜索" className="text-3xl font-semibold tracking-tight" />

        {/* Category GlassTabs — overflow-visible + opaque dark highlight */}
        <div className="overflow-visible">
          <GlassTabs<DirectCategory>
            aria-label="片源分类"
            size="md"
            value={cat}
            onValueChange={(next) => {
              setCat(next);
              if (query.trim()) runSearch(query, next, false);
            }}
            highlightClassName="bg-white shadow-sm dark:bg-[#2a2d36]"
            options={[
              { value: 'all', label: '全部' },
              { value: 'movie', label: '电影' },
              { value: 'tv', label: '剧集' },
            ]}
          />
        </div>
      </div>

      {/* Plain Search & Multi-Filter Panel */}
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          runSearch(query, cat, true);
        }}
        className="space-y-3 rounded-3xl border border-black/10 bg-white p-5 shadow-sm dark:border-white/10 dark:bg-[#14151a]"
      >
        <div className="flex flex-wrap items-center gap-2.5 overflow-visible">
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="输入片名、年份或规格（如 Dune Part Two 2160p、Severance S01）"
            className="h-10 min-w-[240px] flex-1 rounded-xl border border-black/12 bg-black/[0.03] px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/15 dark:bg-white/[0.06] dark:focus:border-white/45"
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
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3 text-xs">
          <div className="flex flex-wrap items-center gap-2">
            {[
              { label: '速度优先', on: speedSort, toggle: () => setSpeedSort((v) => !v) },
              { label: '仅磁力', on: magnetOnly, toggle: () => setMagnetOnly((v) => !v) },
              { label: '仅 4K', on: only4k, toggle: () => setOnly4k((v) => !v) },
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

            <GlassDropdownMenu>
              <GlassDropdownMenuTrigger
                asChild
                aria-label="按索引站筛选"
              >
                <button
                  type="button"
                  data-active={indexer ? 'true' : 'false'}
                  className="lg-pill-btn h-8 px-3.5 !text-xs tabular-nums"
                >
                  <span>
                    {indexer
                      ? `${indexer} (${indexers.find(([n]) => n === indexer)?.[1] ?? 0})`
                      : `全部索引站${results.length ? ` (${results.length})` : ''}`}
                  </span>
                  <ChevronDown className="size-3.5 opacity-65" strokeWidth={2.25} />
                </button>
              </GlassDropdownMenuTrigger>
              <GlassDropdownMenuContent align="start" className="min-w-44 text-xs">
                <GlassDropdownMenuItem
                  onSelect={() => setIndexer('')}
                  className="!h-8.5 !text-xs"
                >
                  <Check className={`size-3.5 ${indexer === '' ? 'opacity-100' : 'opacity-0'}`} />
                  <span>全部索引站{results.length ? ` (${results.length})` : ''}</span>
                </GlassDropdownMenuItem>
                {indexers.map(([name, cnt]) => (
                  <GlassDropdownMenuItem
                    key={name}
                    onSelect={() => setIndexer(name)}
                    className="!h-8.5 !text-xs"
                  >
                    <Check className={`size-3.5 ${indexer === name ? 'opacity-100' : 'opacity-0'}`} />
                    <span>
                      {name} ({cnt})
                    </span>
                  </GlassDropdownMenuItem>
                ))}
              </GlassDropdownMenuContent>
            </GlassDropdownMenu>
          </div>

          <span className="opacity-55 tabular-nums">{metaText}</span>
        </div>
      </form>

      {error && (
        <div className="rounded-2xl border border-red-500/30 bg-red-500/10 px-5 py-4 text-sm text-red-500">
          搜索失败：{error}
        </div>
      )}

      {!error && (results.length > 0 || loading) ? (
        <ReleaseList
          items={filtered}
          loading={loading}
          loadingQuery={query}
          status={status}
          disk={disk}
          probeCache={probeCache}
          grabbedGuids={grabbedGuids}
          onProbeUpdated={onProbeUpdated}
          onGrabbed={onGrabbed}
          onGoDownloads={onGoDownloads}
          onRefreshStatus={onRefreshStatus}
        />
      ) : (
        !error && (
          <div className="rounded-2xl border border-dashed border-black/15 px-6 py-14 text-center text-sm text-balance opacity-60 dark:border-white/15">
            输入片名或规格回车搜索，结果将按可用节点排序。
          </div>
        )
      )}
    </section>
  );
}
