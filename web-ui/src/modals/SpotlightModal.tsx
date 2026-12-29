import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { Loader2, Search } from 'lucide-react';
import { GlassButton } from '@/components/liquid-glass';
import { GlassDialog, GlassDialogContent } from '@/components/liquid-glass/glass-dialog';
import { toast } from '@/components/liquid-glass/glass-toast';
import { apiJson, tmdbProxyImg } from '@/lib/api';
import { matchSpotlightCommands, type SpotlightCommand } from '@/lib/commands';
import { BRAND_LABELS } from '@/lib/format';
import type { MediaCard, StackSnapshot } from '@/lib/types';

export interface SpotlightModalProps {
  open: boolean;
  status: StackSnapshot | null;
  isDark: boolean;
  commands: SpotlightCommand[];
  onClose: () => void;
  onSelectBrand: (brand: string) => void;
  onDirectSearch: (query: string) => void;
  onOpenTitle: (card: MediaCard) => void;
  onOpenPerson: (id: number) => void;
}

type FlatRow =
  | { kind: 'cmd'; cmd: SpotlightCommand }
  | { kind: 'media'; card: MediaCard };

export function SpotlightModal({
  open,
  status,
  isDark,
  commands,
  onClose,
  onSelectBrand,
  onDirectSearch,
  onOpenTitle,
  onOpenPerson,
}: SpotlightModalProps) {
  const [query, setQuery] = useState('');
  const [tmdbItems, setTmdbItems] = useState<MediaCard[]>([]);
  const [loading, setLoading] = useState(false);
  const [activeIdx, setActiveIdx] = useState(-1);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setActiveIdx(-1);
    const t = window.setTimeout(() => {
      inputRef.current?.focus();
      inputRef.current?.select();
    }, 30);
    return () => window.clearTimeout(t);
  }, [open]);

  const trimmed = query.trim();
  const { isExplicit, matched: matchedCmds } = useMemo(
    () => matchSpotlightCommands(trimmed, commands),
    [trimmed, commands],
  );

  useEffect(() => {
    if (!open || !trimmed || isExplicit || !status?.hasTmdbKey) {
      setTmdbItems([]);
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    const timer = window.setTimeout(() => {
      apiJson<MediaCard[]>(`/api/tmdb/search?q=${encodeURIComponent(trimmed)}`)
        .then((items) => {
          if (!cancelled) setTmdbItems((items || []).slice(0, 8));
        })
        .catch(() => {
          if (!cancelled) setTmdbItems([]);
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    }, 240);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, trimmed, isExplicit, status?.hasTmdbKey]);

  const rows = useMemo<FlatRow[]>(() => {
    const out: FlatRow[] = matchedCmds.map((cmd) => ({ kind: 'cmd', cmd }));
    if (!isExplicit) {
      for (const card of tmdbItems) out.push({ kind: 'media', card });
    }
    return out;
  }, [matchedCmds, tmdbItems, isExplicit]);

  useEffect(() => {
    setActiveIdx(isExplicit && rows.length > 0 ? 0 : -1);
  }, [isExplicit, rows.length, trimmed]);

  const runRow = async (row: FlatRow) => {
    onClose();
    if (row.kind === 'cmd') {
      try {
        await row.cmd.run();
      } catch (e) {
        toast.error((e as Error).message);
      }
      return;
    }
    if (row.card.kind === 'person') onOpenPerson(row.card.id);
    else onOpenTitle(row.card);
  };

  const onKeyDown = (ev: KeyboardEvent<HTMLInputElement>) => {
    if (ev.key === 'ArrowDown' && rows.length > 0) {
      ev.preventDefault();
      setActiveIdx((i) => (i + 1) % rows.length);
    } else if (ev.key === 'ArrowUp' && rows.length > 0) {
      ev.preventDefault();
      setActiveIdx((i) => (i <= 0 ? rows.length - 1 : i - 1));
    }
  };

  const quickCmdIds = ['go-downloads', 'pause-all', 'cap-500', 'sleep-all'];
  const quickCmds = commands.filter((c) => quickCmdIds.includes(c.id));

  return (
    <GlassDialog open={open} onOpenChange={(v) => !v && onClose()}>
      <GlassDialogContent
        dim={0.5}
        tint={isDark ? 0.66 : 0.80}
        blur={16}
        optics={{
          borderAlpha: isDark ? 0.22 : 0.12,
          borderWidth: 0.75,
          dark: { tintColor: '#12141b', borderColor: '#ffffff', borderAlpha: 0.22 },
        }}
        className="!w-[min(680px,calc(100vw-24px))] !rounded-[28px] !p-0"
      >
        <div className="relative z-10 overflow-hidden rounded-[28px] text-neutral-900 dark:text-[#f5f5f7]">
          {/* 48px Command & Search Bar */}
          <form
            onSubmit={(ev) => {
              ev.preventDefault();
              if (activeIdx >= 0 && rows[activeIdx]) {
                runRow(rows[activeIdx]);
                return;
              }
              if (!trimmed) return;
              if (!status?.hasTmdbKey) {
                onClose();
                onDirectSearch(trimmed);
              }
            }}
            className="flex h-14 items-center gap-3 border-b border-black/10 px-4 dark:border-white/12"
          >
            <Search className="size-4.5 shrink-0 opacity-70" strokeWidth={2.25} />
            <input
              ref={inputRef}
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={onKeyDown}
              placeholder="搜索影片、影人，或输入 > 执行命令..."
              autoComplete="off"
              className="flex-1 bg-transparent text-[15px] outline-none placeholder:opacity-45"
            />
            <GlassButton
              size="sm"
              material="tinted"
              className="bg-black/[0.07] text-neutral-900 dark:bg-white/14 dark:text-white"
              onClick={() => {
                onClose();
                onDirectSearch(trimmed);
              }}
            >
              直搜种子
            </GlassButton>
          </form>

          {/* Body */}
          <div className="max-h-[58vh] space-y-3 overflow-y-auto p-4">
            {!trimmed && (
              <div className="space-y-3">
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="opacity-50">快捷厂牌：</span>
                  {Object.entries(BRAND_LABELS)
                    .slice(0, 5)
                    .map(([k, l]) => (
                      <button
                        key={k}
                        type="button"
                        onClick={() => {
                          onClose();
                          onSelectBrand(k);
                        }}
                        className="h-7.5 rounded-full border border-black/10 bg-black/[0.04] px-3 font-medium whitespace-nowrap transition-colors hover:bg-black/10 dark:border-white/12 dark:bg-white/[0.06] dark:hover:bg-white/14"
                      >
                        {l.split(' ')[0]}
                      </button>
                    ))}
                </div>
                <div className="flex flex-wrap items-center gap-2 border-t border-black/8 pt-3 text-xs dark:border-white/8">
                  <span className="opacity-50">命令（输入 &gt;）：</span>
                  {quickCmds.map((c) => (
                    <button
                      key={c.id}
                      type="button"
                      onClick={() => runRow({ kind: 'cmd', cmd: c })}
                      className="h-7.5 rounded-full border border-black/10 bg-black/[0.04] px-3 font-medium whitespace-nowrap transition-colors hover:bg-black/10 dark:border-white/12 dark:bg-white/[0.06] dark:hover:bg-white/14"
                    >
                      {c.title.split('（')[0]}
                    </button>
                  ))}
                </div>
              </div>
            )}

            {trimmed && matchedCmds.length > 0 && (
              <div className="space-y-1">
                <div className="px-1 text-[11px] font-semibold tracking-wider uppercase opacity-45">
                  命令
                </div>
                {matchedCmds.map((cmd, idx) => (
                  <button
                    key={cmd.id}
                    type="button"
                    onClick={() => runRow({ kind: 'cmd', cmd })}
                    className={`flex w-full items-center gap-3 rounded-xl px-2.5 py-2 text-left transition-colors ${
                      activeIdx === idx
                        ? 'bg-black/10 dark:bg-white/14'
                        : 'hover:bg-black/[0.06] dark:hover:bg-white/[0.08]'
                    }`}
                  >
                    <span className="grid size-8.5 shrink-0 place-items-center rounded-lg border border-black/10 bg-black/[0.05] text-sm font-bold dark:border-white/12 dark:bg-white/[0.08]">
                      {cmd.icon}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div title={cmd.title} className="truncate text-sm font-semibold">{cmd.title}</div>
                      <div title={cmd.meta} className="truncate text-xs opacity-60">{cmd.meta}</div>
                    </div>
                  </button>
                ))}
              </div>
            )}

            {trimmed && isExplicit && matchedCmds.length === 0 && (
              <div className="py-4 text-center text-xs opacity-60">
                未找到匹配指令，试试输入「&gt; 暂停」「&gt; 限速」「&gt; 休眠」「&gt; 网卡」。
              </div>
            )}

            {trimmed && !isExplicit && !status?.hasTmdbKey && (
              <div className="py-2 text-xs opacity-65">
                未配置 TMDB Key，按回车将直接用 Prowlarr 搜索「{trimmed}」。
              </div>
            )}

            {trimmed && !isExplicit && loading && (
              <div className="flex items-center gap-2 py-3 text-xs opacity-65">
                <Loader2 className="size-3.5 animate-spin" />
                <span>正在检索「{trimmed}」...</span>
              </div>
            )}

            {trimmed && !isExplicit && !loading && status?.hasTmdbKey && tmdbItems.length === 0 && (
              <div className="py-3 text-xs opacity-60">
                TMDB 无匹配结果，可点右侧「直搜种子」用 Prowlarr 检索。
              </div>
            )}

            {trimmed && !isExplicit && tmdbItems.length > 0 && (
              <div className="space-y-1">
                {matchedCmds.length > 0 && (
                  <div className="px-1 pt-1 text-[11px] font-semibold tracking-wider uppercase opacity-45">
                    影片与影人
                  </div>
                )}
                {tmdbItems.map((c, idx) => {
                  const flatIndex = matchedCmds.length + idx;
                  const img = tmdbProxyImg(c.posterPath, 'w185');
                  const kLabel = c.kind === 'tv' ? '剧集' : c.kind === 'person' ? '影人' : '电影';
                  return (
                    <button
                      key={`${c.kind}:${c.id}`}
                      type="button"
                      onClick={() => runRow({ kind: 'media', card: c })}
                      className={`flex w-full items-center gap-3 rounded-xl px-2.5 py-2 text-left transition-colors ${
                        activeIdx === flatIndex
                          ? 'bg-black/10 dark:bg-white/14'
                          : 'hover:bg-black/[0.06] dark:hover:bg-white/[0.08]'
                      }`}
                    >
                      {img ? (
                        <img
                          src={img}
                          alt=""
                          className="h-14 w-10 shrink-0 rounded-md bg-black/10 object-cover dark:bg-white/10"
                        />
                      ) : (
                        <div className="h-14 w-10 shrink-0 rounded-md bg-black/10 dark:bg-white/10" />
                      )}
                      <div className="min-w-0 flex-1">
                        <div title={c.title} className="truncate text-sm font-semibold">{c.title}</div>
                        <div
                          title={[kLabel, c.year, c.rating > 0 ? `★ ${c.rating.toFixed(1)}` : '', c.originalTitle && c.originalTitle !== c.title ? c.originalTitle : ''].filter(Boolean).join(' · ')}
                          className="truncate text-xs tabular-nums opacity-60"
                        >
                          {kLabel}
                          {c.year ? ` · ${c.year}` : ''}
                          {c.rating > 0 ? ` · ★ ${c.rating.toFixed(1)}` : ''}
                          {c.originalTitle && c.originalTitle !== c.title
                            ? ` · ${c.originalTitle}`
                            : ''}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      </GlassDialogContent>
    </GlassDialog>
  );
}
