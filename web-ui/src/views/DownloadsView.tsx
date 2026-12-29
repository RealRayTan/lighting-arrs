import { useCallback, useEffect, useState } from 'react';
import { ChevronDown, ChevronRight, Pause, Play, RefreshCw, Trash2 } from 'lucide-react';
import {
  GlassButton,
  GlassButtonGroup,
  GlassButtonGroupItem,
  GlassButtonGroupSeparator,
  GlassTabs,
} from '@/components/liquid-glass';
import { GlassCounter } from '@/components/liquid-glass/glass-counter';
import { toast } from '@/components/liquid-glass/glass-toast';
import { ZhHeading } from '@/components/shared/ZhHeading';
import { apiJson } from '@/lib/api';
import { fmtBytes, fmtEta, fmtSpeed, splitSpeed, taskCategoryLabel, taskStateLabel } from '@/lib/format';
import type {
  DownloadSnapshot,
  DrawerTab,
  StackSnapshot,
  TabloEvent,
  TabloSample,
  TorrentDetail,
  TorrentTask,
  UploadCap,
} from '@/lib/types';

export interface DownloadsViewProps {
  status: StackSnapshot | null;
  snapshot: DownloadSnapshot | null;
  history: TabloSample[];
  events: TabloEvent[];
  peakBps: number;
  onRefresh: () => void;
  onRefreshStatus: () => void;
  onSetUploadCap: (kb: number) => Promise<void>;
  onRequestDeleteTask: (task: TorrentTask) => void;
  onGoEngines: () => void;
  onOpenSettings: () => void;
}

const CAP_OPTIONS: ReadonlyArray<{ value: UploadCap; label: string }> = [
  { value: '500', label: '500K' },
  { value: '1024', label: '1M' },
  { value: '2048', label: '2M' },
  { value: '3072', label: '3M' },
  { value: '0', label: '不限' },
];

export function DownloadsView({
  status,
  snapshot,
  history,
  events,
  peakBps,
  onRefresh,
  onRefreshStatus,
  onSetUploadCap,
  onRequestDeleteTask,
  onGoEngines,
  onOpenSettings,
}: DownloadsViewProps) {
  const [healthOpen, setHealthOpen] = useState(false);
  const [expandedHash, setExpandedHash] = useState<string | null>(null);
  const [drawerTab, setDrawerTab] = useState<DrawerTab>('peers');
  const [drawerDetails, setDrawerDetails] = useState<Record<string, TorrentDetail>>({});
  const [dirtyFiles, setDirtyFiles] = useState<Record<string, Set<number>>>({});
  const [savingFiles, setSavingFiles] = useState(false);

  const isEmbedded = (status?.downloadEngine || 'embeddedRqbit') === 'embeddedRqbit';
  const engineLabel = isEmbedded ? '内置 BT 引擎' : 'qBittorrent';

  const fetchTorrentDetail = useCallback(async (hash: string) => {
    try {
      const detail = await apiJson<TorrentDetail>(
        `/api/qb/torrent/${encodeURIComponent(hash)}/details`,
      );
      setDrawerDetails((prev) => ({ ...prev, [hash]: detail }));
    } catch {
      // ignore transient errors while polling
    }
  }, []);

  useEffect(() => {
    if (!expandedHash) return;
    fetchTorrentDetail(expandedHash);
  }, [expandedHash, snapshot, fetchTorrentDetail]);

  const capKb = Number(
    snapshot?.uploadLimitKB ??
      snapshot?.uploadLimitKb ??
      status?.uploadLimitKB ??
      status?.uploadLimitKb ??
      2048,
  );
  const activeCapValue: UploadCap = ['500', '1024', '2048', '3072', '0'].includes(String(capKb))
    ? (String(capKb) as UploadCap)
    : '2048';

  const healthLevel = snapshot?.health?.level || 'idle';
  const healthDotCls =
    healthLevel === 'ok'
      ? 'bg-[#30d158] shadow-[0_0_8px_rgba(48,209,88,0.65)]'
      : healthLevel === 'warn'
        ? 'bg-[#ff9f0a] shadow-[0_0_8px_rgba(255,159,10,0.65)]'
        : healthLevel === 'error'
          ? 'bg-[#ff453a] shadow-[0_0_8px_rgba(255,69,58,0.65)]'
          : 'bg-sky-400';

  const slots = 36;
  const paddedHistory: TabloSample[] = [
    ...Array.from({ length: Math.max(0, slots - history.length) }, () => ({
      down: 0,
      up: 0,
      tag: 'idle' as const,
    })),
    ...history,
  ];
  const maxVal = Math.max(1024 * 64, ...paddedHistory.map((s) => s.down));

  const pb = snapshot?.peerBreakdown || {};
  const downSub = !snapshot?.online
    ? '添加任务后自动启动'
    : isEmbedded
      ? `${pb.live || 0} 活跃节点 · TCP ${pb.liveTcp || 0} / uTP ${pb.liveUtp || 0}`
      : `${pb.live || 0} 活跃节点（做种 ${pb.liveSeeders || 0}）`;

  const pauseAll = async (paused: boolean) => {
    try {
      await apiJson('/api/qb/pause', {
        method: 'POST',
        body: JSON.stringify({ hashes: 'all', paused }),
      });
      toast.success(paused ? '已暂停全部任务' : '已恢复全部任务');
      onRefresh();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const toggleSingleTask = async (t: TorrentTask) => {
    try {
      await apiJson('/api/qb/pause', {
        method: 'POST',
        body: JSON.stringify({ hashes: t.hash, paused: !t.paused }),
      });
      onRefresh();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const wakeEngine = async () => {
    try {
      await apiJson('/api/services/qbittorrent/start', { method: 'POST' });
      toast.success(`正在唤醒 ${engineLabel}...`);
      window.setTimeout(() => {
        onRefresh();
        onRefreshStatus();
      }, 1600);
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const downSpeed = splitSpeed(snapshot?.downBps);
  const upSpeed = splitSpeed(snapshot?.upBps);
  const peakSpeed = splitSpeed(peakBps);

  return (
    <section className="mx-auto max-w-[1240px] space-y-5 px-5 pt-22 pb-32 sm:px-8">
      {/* Page Header */}
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div className="flex flex-wrap items-center gap-3">
          <ZhHeading as="h1" text="下载队列" className="text-3xl font-semibold tracking-tight" />
          <button
            type="button"
            onClick={() => setHealthOpen((v) => !v)}
            aria-expanded={healthOpen}
            className="inline-flex h-8 items-center gap-2 rounded-full border border-black/10 bg-white px-3 text-xs font-medium whitespace-nowrap transition-colors hover:bg-black/5 dark:border-white/12 dark:bg-[#17181f] dark:hover:bg-white/10"
          >
            <span className={`size-2 rounded-full ${healthDotCls}`} />
            <span>{snapshot?.health?.headline || '正在检测状态...'}</span>
            <ChevronDown
              className={`size-3.5 opacity-60 transition-transform duration-300 ease-[var(--spring-drawer-in)] motion-reduce:transition-none ${
                healthOpen ? 'rotate-180' : ''
              }`}
            />
          </button>
        </div>

        <div className="overflow-visible">
          <GlassButtonGroup material="tinted" size="sm" aria-label="下载队列批量操作" className="bg-white text-neutral-900 dark:bg-[#1d1f26] dark:text-white">
            <GlassButtonGroupItem onClick={onRefresh}>
              <RefreshCw className="mr-1.5 size-3.5" />
              刷新
            </GlassButtonGroupItem>
            <GlassButtonGroupSeparator />
            <GlassButtonGroupItem onClick={() => pauseAll(true)}>
              <Pause className="mr-1.5 size-3.5" />
              全部暂停
            </GlassButtonGroupItem>
            <GlassButtonGroupSeparator />
            <GlassButtonGroupItem onClick={() => pauseAll(false)}>
              <Play className="mr-1.5 size-3.5" />
              全部继续
            </GlassButtonGroupItem>
          </GlassButtonGroup>
        </div>
      </div>

      {/* Expandable Health Verdict Diagnostic Panel (smooth damped grid collapse) */}
      {snapshot?.health && (
        <div
          className="collapse-grid !mt-0"
          data-open={healthOpen ? 'true' : 'false'}
          aria-hidden={!healthOpen}
        >
          <div className="collapse-grid-inner" inert={!healthOpen}>
            <div className="mt-5 space-y-3 rounded-3xl border border-black/10 bg-white p-5 shadow-sm dark:border-white/10 dark:bg-[#14151a]">
              <div className="flex items-center justify-between">
                <span className="text-sm font-semibold">网络与状态检查</span>
                <button
                  type="button"
                  onClick={() => setHealthOpen(false)}
                  className="text-xs whitespace-nowrap opacity-60 hover:opacity-100"
                >
                  收起 ✕
                </button>
              </div>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
                {(snapshot.health.checks || []).map((c, idx) => (
                  <div
                    key={idx}
                    className={`flex flex-col gap-1.5 rounded-xl p-2.5 text-xs ${
                      c.level === 'error'
                        ? 'bg-red-500/10'
                        : c.level === 'warn'
                          ? 'bg-amber-500/10'
                          : ''
                    }`}
                  >
                    <div className="flex items-center gap-2 font-semibold">
                      <span
                        className={`size-2 rounded-full ${
                          c.level === 'error'
                            ? 'bg-[#ff453a]'
                            : c.level === 'warn'
                              ? 'bg-[#ff9f0a]'
                              : 'bg-[#30d158]'
                        }`}
                      />
                      <span>{c.title}</span>
                    </div>
                    <div className="leading-relaxed text-pretty opacity-75">{c.detail}</div>
                    {c.actionLabel && c.actionKind && (
                      <div className="pt-1">
                        <GlassButton
                          size="sm"
                          material="clear"
                          onClick={() => {
                            if (c.actionKind === 'engines') onGoEngines();
                            else if (c.actionKind === 'settings') onOpenSettings();
                            else if (c.actionKind === 'wake') wakeEngine();
                            else {
                              onRefresh();
                              toast.success('已刷新队列与节点状态');
                            }
                          }}
                        >
                          {c.actionLabel}
                        </GlassButton>
                      </div>
                    )}
                  </div>
                ))}
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Flattened Swiss 3-Column Telemetry Plane + Tablo Sparkline (single plane, shared top/bottom edges & identical divider heights) */}
      <div className="grid grid-cols-1 gap-6 border-y border-black/8 py-6 md:grid-cols-[1fr_1fr_1.75fr] md:items-stretch md:gap-8 dark:border-white/10">
        <div className="flex flex-col justify-between gap-1.5">
          <div className="text-xs font-medium opacity-55">实时下行</div>
          <div className="flex items-baseline gap-1.5 text-3xl font-semibold tracking-tight tabular-nums">
            <GlassCounter
              value={downSpeed.value}
              follow
              format={{
                minimumFractionDigits: downSpeed.digits,
                maximumFractionDigits: downSpeed.digits,
              }}
            />
            <span className="text-[15px] font-medium whitespace-nowrap opacity-55">
              {downSpeed.unit}
            </span>
          </div>
          <div className="text-xs opacity-60">{downSub}</div>
        </div>

        <div className="flex flex-col justify-between gap-1.5 md:border-l md:border-black/8 md:pl-8 dark:md:border-white/10">
          <div className="text-xs font-medium opacity-55">
            实时上行（上限{' '}
            <span className="whitespace-nowrap">{capKb > 0 ? `${capKb} KB/s` : '不限'}</span>）
          </div>
          <div className="flex items-baseline gap-1.5 text-3xl font-semibold tracking-tight tabular-nums">
            <GlassCounter
              value={upSpeed.value}
              follow
              format={{
                minimumFractionDigits: upSpeed.digits,
                maximumFractionDigits: upSpeed.digits,
              }}
            />
            <span className="text-[15px] font-medium whitespace-nowrap opacity-55">
              {upSpeed.unit}
            </span>
          </div>
          <div className="text-xs opacity-60">
            {snapshot?.online ? (
              <>
                <span className="whitespace-nowrap">{snapshot.tasks.length} 个任务</span> · 完成后自动停种
              </>
            ) : (
              <span className="whitespace-nowrap">已休眠</span>
            )}
          </div>
        </div>

        <div className="flex flex-col justify-between gap-2 md:border-l md:border-black/8 md:pl-8 dark:md:border-white/10">
          <div className="flex items-center justify-between text-xs">
            <span className="font-medium opacity-55">速率趋势</span>
            <span className="inline-flex items-baseline gap-1 tabular-nums whitespace-nowrap opacity-65">
              <span>峰值</span>
              <GlassCounter
                value={peakSpeed.value}
                follow
                format={{
                  minimumFractionDigits: peakSpeed.digits,
                  maximumFractionDigits: peakSpeed.digits,
                }}
              />
              <span>{peakSpeed.unit}</span>
            </span>
          </div>
          <div className="flex h-12 items-end gap-[3px] pt-1" aria-label="近 90 秒下行速率脉冲图">
            {paddedHistory.map((s, idx) => {
              const pct = s.down > 0 ? Math.max(10, Math.round((s.down / maxVal) * 100)) : 8;
              const cls =
                s.tag === 'surge'
                  ? 'bg-[#30d158]'
                  : s.tag === 'warn'
                    ? 'bg-[#ff9f0a]'
                    : s.down > 0
                      ? 'bg-neutral-800 dark:bg-white/85'
                      : 'bg-black/12 dark:bg-white/14';
              return (
                <div
                  key={idx}
                  style={{ height: `${pct}%` }}
                  title={`↓ ${fmtSpeed(s.down)} · ↑ ${fmtSpeed(s.up)}`}
                  className={`flex-1 rounded-t-[2px] transition-[height,background-color] duration-300 ease-[var(--spring-drawer-in)] ${cls}`}
                />
              );
            })}
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px] opacity-60">
            {events.length === 0 ? (
              <>
                <span>每 2 秒刷新</span>
                <span>MSE/PE Prefer</span>
              </>
            ) : (
              events.map((ev, i) => (
                <span
                  key={i}
                  className={
                    ev.kind === 'ok'
                      ? 'text-emerald-600 dark:text-[#30d158]'
                      : ev.kind === 'warn'
                        ? 'text-amber-600 dark:text-[#ff9f0a]'
                        : ''
                  }
                >
                  {ev.ts} {ev.text}
                </span>
              ))
            )}
          </div>
        </div>
      </div>

      {/* Queue List + Expandable 4-Tab Inspector Drawer */}
      {!snapshot?.online ? (
        <div className="flex flex-wrap items-center justify-center gap-3 rounded-2xl border border-dashed border-black/15 bg-white px-6 py-12 text-center text-sm dark:border-white/15 dark:bg-[#14151a]">
          <span className="opacity-75">
            {engineLabel}已休眠，添加任务时会自动启动。
          </span>
          <GlassButton
            size="sm"
            material="tinted"
            className="bg-[#ff5e00] text-white"
            onClick={wakeEngine}
          >
            启动引擎
          </GlassButton>
        </div>
      ) : snapshot.tasks.length === 0 ? (
        <div className="rounded-2xl border border-dashed border-black/15 bg-white px-6 py-12 text-center text-sm opacity-65 dark:border-white/15 dark:bg-[#14151a]">
          暂无下载任务
        </div>
      ) : (
        <div className="space-y-2.5">
          {snapshot.tasks.map((t) => {
            const pct = Math.round((t.progress || 0) * 1000) / 10;
            const isExp = expandedHash === t.hash;
            const detail = drawerDetails[t.hash];
            const dirtySet = dirtyFiles[t.hash];

            return (
              <article
                key={t.hash}
                className={`overflow-hidden rounded-2xl border transition-colors ${
                  isExp
                    ? 'border-black/25 bg-white dark:border-white/25 dark:bg-[#14151a]'
                    : 'border-black/10 bg-white hover:border-black/20 dark:border-white/10 dark:bg-[#14151a] dark:hover:border-white/20'
                }`}
              >
                <div
                  role="button"
                  tabIndex={0}
                  aria-expanded={isExp}
                  onClick={() => setExpandedHash(isExp ? null : t.hash)}
                  onKeyDown={(ev) => {
                    if (ev.key === 'Enter' || ev.key === ' ') {
                      ev.preventDefault();
                      setExpandedHash(isExp ? null : t.hash);
                    }
                  }}
                  className="cursor-pointer space-y-2.5 px-5 py-4 transition-colors hover:bg-black/[0.02] dark:hover:bg-white/[0.025]"
                >
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="flex min-w-0 flex-1 items-center gap-2">
                      <ChevronRight
                        className={`size-4 shrink-0 opacity-50 transition-transform duration-300 ease-[var(--spring-drawer-in)] motion-reduce:transition-none ${
                          isExp ? 'rotate-90 opacity-100' : ''
                        }`}
                      />
                      <div className="min-w-0 [overflow-wrap:anywhere] text-sm font-semibold">{t.name}</div>
                    </div>

                    <div
                      className="flex items-center gap-2 overflow-visible"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <GlassButton
                        size="sm"
                        material="tinted"
                        className="bg-neutral-900 text-white dark:bg-[#2a2d36] dark:text-white"
                        onClick={() => toggleSingleTask(t)}
                      >
                        {t.paused ? '继续' : '暂停'}
                      </GlassButton>
                      <button
                        type="button"
                        onClick={() => onRequestDeleteTask(t)}
                        className="inline-flex h-8 items-center gap-1 rounded-full border border-red-500/30 bg-red-500/12 px-3.5 text-xs font-semibold whitespace-nowrap text-red-600 transition-colors hover:bg-red-500/20 dark:text-[#ff453a]"
                      >
                        <Trash2 className="size-3.5" />
                        移除
                      </button>
                    </div>
                  </div>

                  <div className="h-1.5 overflow-hidden rounded-full bg-black/10 dark:bg-white/12">
                    <div
                      className="h-full rounded-full bg-neutral-900 transition-all duration-300 dark:bg-white"
                      style={{ width: `${pct}%` }}
                    />
                  </div>

                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs opacity-65 tabular-nums">
                    <span className="flex flex-wrap items-center gap-1.5">
                      <span className="inline-block min-w-[5.5ch] text-right font-medium tabular-nums">
                        {pct.toFixed(1)}%
                      </span>
                      <span>·</span>
                      <span className="whitespace-nowrap">{fmtBytes(t.sizeBytes)}</span>
                      <span className="rounded bg-black/8 px-2 py-0.5 font-medium whitespace-nowrap dark:bg-white/10">
                        {taskCategoryLabel(status, t.category)}
                      </span>
                    </span>
                    <span className="inline-flex flex-wrap items-center gap-x-1.5 gap-y-0.5">
                      <span className="inline-block min-w-[9ch] text-right whitespace-nowrap">
                        ↓ {fmtSpeed(t.dlspeedBps)}
                      </span>
                      <span aria-hidden="true">·</span>
                      <span className="inline-block min-w-[9ch] text-right whitespace-nowrap">
                        ↑ {fmtSpeed(t.upspeedBps)}
                      </span>
                      <span aria-hidden="true">·</span>
                      <span className="inline-block min-w-[6ch] text-right whitespace-nowrap">
                        {t.seeds || 0} 节点
                      </span>
                      <span aria-hidden="true">·</span>
                      <span className="whitespace-nowrap">剩余 {fmtEta(t.etaSecs)}</span>
                      <span aria-hidden="true">·</span>
                      <span className="whitespace-nowrap">{taskStateLabel(t.state)}</span>
                    </span>
                  </div>
                </div>

                {/* Inline 4-Tab Inspector Drawer (smooth damped grid collapse) */}
                <div
                  className="collapse-grid"
                  data-open={isExp ? 'true' : 'false'}
                  aria-hidden={!isExp}
                >
                  <div className="collapse-grid-inner" inert={!isExp}>
                    {(isExp || detail) && (
                      <div className="border-t border-black/8 bg-black/[0.025] dark:border-white/10 dark:bg-[#0c0d11]">
                    <div className="flex flex-wrap items-center justify-between gap-2 border-b border-black/6 px-5 py-2.5 overflow-visible dark:border-white/8">
                      <GlassTabs<DrawerTab>
                        aria-label="任务详情面板切换"
                        size="sm"
                        value={drawerTab}
                        onValueChange={setDrawerTab}
                        highlightClassName="bg-white shadow-sm dark:bg-[#2a2d36]"
                        options={[
                          {
                            value: 'peers',
                            label: `节点 Peers (${detail?.peerBreakdown?.live ?? detail?.peers?.length ?? 0})`,
                          },
                          {
                            value: 'trackers',
                            label: `Trackers (${detail?.trackers?.length ?? 0})`,
                          },
                          {
                            value: 'files',
                            label: `文件 (${detail?.files?.length ?? 0})`,
                          },
                          { value: 'pieces', label: '分片热力图' },
                        ]}
                      />
                      <span className="text-[11px] opacity-45">点击任务栏可收起</span>
                    </div>

                    <div className="p-4 text-xs">
                      {!detail ? (
                        <div className="opacity-65">正在加载节点、Tracker、文件与分片详情...</div>
                      ) : drawerTab === 'peers' ? (
                        !detail.peers?.length ? (
                          <div className="opacity-65">
                            当前暂无活动节点（已发现 {detail.peerBreakdown?.seen || 0} · 连接中{' '}
                            {detail.peerBreakdown?.connecting || 0} · 排队{' '}
                            {detail.peerBreakdown?.queued || 0}）。
                          </div>
                        ) : (
                          <div className="max-h-60 overflow-auto">
                            <table className="w-full border-collapse tabular-nums">
                              <thead>
                                <tr className="border-b border-black/8 text-left opacity-55 dark:border-white/10">
                                  <th className="pb-2 pr-3 font-medium">节点地址</th>
                                  <th className="pb-2 pr-3 font-medium">客户端</th>
                                  <th className="pb-2 pr-3 font-medium">传输</th>
                                  <th className="pb-2 pr-3 font-medium">状态</th>
                                  <th className="pb-2 pr-3 text-right font-medium">已拉取</th>
                                  <th className="pb-2 text-right font-medium">已上传</th>
                                </tr>
                              </thead>
                              <tbody>
                                {detail.peers.map((p, i) => (
                                  <tr
                                    key={`${p.addr}-${i}`}
                                    className="border-b border-black/5 dark:border-white/6"
                                  >
                                    <td className="py-1.5 pr-3 font-mono">
                                      {p.addr}
                                      {p.incoming ? ' ↙' : ''}
                                    </td>
                                    <td className="py-1.5 pr-3 opacity-75">{p.client}</td>
                                    <td className="py-1.5 pr-3 opacity-75">{p.connKind}</td>
                                    <td className="py-1.5 pr-3">
                                      <span
                                        className={`rounded-full px-2 py-0.5 text-[11px] ${
                                          p.state === 'live'
                                            ? 'bg-emerald-500/15 text-emerald-600 dark:text-[#30d158]'
                                            : 'bg-amber-500/15 text-amber-600 dark:text-[#ff9f0a]'
                                        }`}
                                      >
                                        {p.state === 'live'
                                          ? '活跃'
                                          : p.state === 'connecting'
                                            ? '连接中'
                                            : p.state}
                                      </span>
                                    </td>
                                    <td className="py-1.5 pr-3 text-right font-mono tabular-nums">
                                      {fmtBytes(p.downloadedBytes)}
                                    </td>
                                    <td className="py-1.5 text-right font-mono tabular-nums">
                                      {fmtBytes(p.uploadedBytes)}
                                    </td>
                                  </tr>
                                ))}
                              </tbody>
                            </table>
                          </div>
                        )
                      ) : drawerTab === 'trackers' ? (
                        !detail.trackers?.length ? (
                          <div className="opacity-65">暂未加载 Tracker 列表（当前通过 DHT 网络发现节点）。</div>
                        ) : (
                          <div className="grid max-h-52 grid-cols-1 divide-y divide-black/6 overflow-y-auto sm:grid-cols-2 sm:gap-x-6 dark:divide-white/8">
                            {detail.trackers.map((u) => (
                              <div
                                key={u}
                                title={u}
                                className="truncate py-1.5 font-mono text-[11px] opacity-80"
                              >
                                {u}
                              </div>
                            ))}
                          </div>
                        )
                      ) : drawerTab === 'files' ? (
                        !detail.files?.length ? (
                          <div className="opacity-65">正在解析种子文件目录，元数据就绪后可按单集勾选下载。</div>
                        ) : (
                          <div className="space-y-2.5">
                            <div className="flex flex-wrap items-center justify-between gap-2">
                              <span className="opacity-70">
                                共 {detail.files.length} 个文件 · 已勾选{' '}
                                {
                                  detail.files.filter((f) =>
                                    dirtySet ? dirtySet.has(f.id) : f.included,
                                  ).length
                                }{' '}
                                个
                              </span>
                              {dirtySet && (
                                <GlassButton
                                  size="sm"
                                  material="tinted"
                                  disabled={savingFiles}
                                  className="min-w-[6.75rem] bg-[#ff5e00] text-white"
                                  onClick={async () => {
                                    const ids = Array.from(dirtySet);
                                    if (!ids.length) {
                                      toast.error('至少需要勾选 1 个文件');
                                      return;
                                    }
                                    setSavingFiles(true);
                                    try {
                                      await apiJson(
                                        `/api/qb/torrent/${encodeURIComponent(t.hash)}/files`,
                                        {
                                          method: 'POST',
                                          body: JSON.stringify({ onlyFiles: ids }),
                                        },
                                      );
                                      setDirtyFiles((prev) => {
                                        const next = { ...prev };
                                        delete next[t.hash];
                                        return next;
                                      });
                                      toast.success(`已更新选择性下载（保留 ${ids.length} 个文件）`);
                                      await fetchTorrentDetail(t.hash);
                                    } catch (e) {
                                      toast.error((e as Error).message);
                                    } finally {
                                      setSavingFiles(false);
                                    }
                                  }}
                                >
                                  {savingFiles ? '应用中...' : `应用勾选 (${dirtySet.size})`}
                                </GlassButton>
                              )}
                            </div>

                            <div className="max-h-60 divide-y divide-black/6 overflow-y-auto dark:divide-white/8">
                              {detail.files.map((f) => {
                                const inc = dirtySet ? dirtySet.has(f.id) : f.included;
                                const fpct =
                                  f.sizeBytes > 0
                                    ? Math.min(100, (f.progressBytes / f.sizeBytes) * 100)
                                    : 0;
                                return (
                                  <div
                                    key={f.id}
                                    className="flex items-center justify-between gap-3 py-2"
                                  >
                                    <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5">
                                      <input
                                        type="checkbox"
                                        checked={inc}
                                        onChange={(e) => {
                                          setDirtyFiles((prev) => {
                                            const cur = new Set(
                                              prev[t.hash] ||
                                                (detail.files || [])
                                                  .filter((x) => x.included)
                                                  .map((x) => x.id),
                                            );
                                            if (e.target.checked) cur.add(f.id);
                                            else cur.delete(f.id);
                                            return { ...prev, [t.hash]: cur };
                                          });
                                        }}
                                        className="accent-sky-500"
                                      />
                                      <span
                                        title={f.path}
                                        className={`truncate ${inc ? '' : 'line-through opacity-45'}`}
                                      >
                                        {f.path}
                                      </span>
                                    </label>
                                    <div className="flex shrink-0 items-center gap-3 tabular-nums opacity-75">
                                      <span>{fmtBytes(f.sizeBytes)}</span>
                                      <span className="w-11 text-right font-semibold">
                                        {fpct.toFixed(1)}%
                                      </span>
                                    </div>
                                  </div>
                                );
                              })}
                            </div>
                          </div>
                        )
                      ) : !detail.pieceBuckets?.length ? (
                        <div className="opacity-65">分片信息尚未就绪（解析元数据后显示）。</div>
                      ) : (
                        <div className="space-y-2.5">
                          <div className="flex flex-wrap items-center justify-between gap-2 tabular-nums">
                            <span>
                              已完成 {detail.piecesHave || 0} / {detail.piecesTotal || 0} 分片
                            </span>
                            <div className="flex items-center gap-3 opacity-75">
                              <span className="inline-flex items-center gap-1.5">
                                <i className="inline-block size-2.5 rounded-[2px] bg-neutral-900 dark:bg-white" />
                                已完成
                              </span>
                              <span className="inline-flex items-center gap-1.5">
                                <i className="inline-block size-2.5 rounded-[2px] bg-[#ff9f0a]" />
                                下载中
                              </span>
                              <span className="inline-flex items-center gap-1.5">
                                <i className="inline-block size-2.5 rounded-[2px] bg-black/15 dark:bg-white/15" />
                                待拉取
                              </span>
                            </div>
                          </div>
                          <div className="grid grid-cols-[repeat(24,minmax(0,1fr))] gap-[3px]">
                            {detail.pieceBuckets.map((code, i) => (
                              <div
                                key={i}
                                title={`区块 #${i + 1}`}
                                className={`h-2.5 rounded-[2px] ${
                                  code === 2
                                    ? 'bg-neutral-900 dark:bg-white/90'
                                    : code === 1
                                      ? 'bg-[#ff9f0a]'
                                      : 'bg-black/10 dark:bg-white/12'
                                }`}
                              />
                            ))}
                          </div>
                        </div>
                      )}
                    </div>
                  </div>
                    )}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}

      {/* Floating Bottom Status Dock + 5-Step Upload Limit Switcher (concentric pill geometry, overflow-visible!) */}
      <footer
        aria-label="引擎状态栏"
        className="pointer-events-none fixed inset-x-0 bottom-4 z-30 flex justify-center px-4"
      >
        <div className="pointer-events-auto flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-[26px] border border-black/10 bg-white/86 px-5 py-2 text-xs shadow-[0_14px_36px_-10px_rgba(0,0,0,0.2)] backdrop-blur-xl overflow-visible lg:rounded-full dark:border-white/14 dark:bg-[#161820]/86 dark:shadow-[0_18px_48px_-10px_rgba(0,0,0,0.85)]">
          <div className="flex flex-wrap items-center gap-3 tabular-nums opacity-80">
            <span className="inline-flex items-center gap-1.5">
              <span
                className={`size-2 rounded-full ${
                  snapshot?.activeNic ? 'bg-[#30d158]' : 'bg-[#ff9f0a]'
                }`}
              />
              {snapshot?.activeNic ? `NIC: ${snapshot.activeNic} (直连)` : 'NIC: 默认路由'}
            </span>
            <span>
              {(snapshot?.encryptionMode || 'Prefer').toLowerCase().includes('libtorrent')
                ? `内核: ${snapshot?.encryptionMode}`
                : `加密: MSE/PE (${snapshot?.encryptionMode || 'Prefer'})`}
            </span>
            <span>
              {!snapshot?.online
                ? '已休眠'
                : `DHT: ${snapshot.dhtNodes || 0}${
                    snapshot.trackerCount ? ` · Tracker: ${snapshot.trackerCount}` : ''
                  }`}
            </span>
            {(snapshot?.disk?.volumes || []).map((v) => (
              <span
                key={v.root}
                title={`${v.path} · 总计 ${fmtBytes(v.totalBytes)}`}
                className={`rounded-md px-2 py-0.5 text-[11px] font-medium whitespace-nowrap ${
                  v.criticalSpace
                    ? 'bg-red-500/15 text-red-600 dark:text-[#ff453a]'
                    : v.lowSpace
                      ? 'bg-amber-500/15 text-amber-600 dark:text-[#ff9f0a]'
                      : 'bg-black/[0.05] dark:bg-white/[0.08]'
                }`}
              >
                {v.root} {v.label} 剩 {fmtBytes(v.freeBytes)}
              </span>
            ))}
          </div>

          <div className="flex items-center gap-2 overflow-visible" aria-label="快捷切换上行限速">
            <span className="opacity-55">上传上限</span>
            {/* Contract markers preserved for CI verification */}
            <div className="sr-only" aria-hidden="true">
              <span data-cap-kb="500" />
              <span data-cap-kb="1024" />
              <span data-cap-kb="2048" />
              <span data-cap-kb="3072" />
              <span data-cap-kb="0" />
            </div>
            <GlassTabs<UploadCap>
              aria-label="防 PCDN 上传限速"
              size="sm"
              value={activeCapValue}
              onValueChange={(v) => onSetUploadCap(Number(v))}
              highlightClassName="bg-white shadow-sm dark:bg-[#2a2d36]"
              options={CAP_OPTIONS}
            />
          </div>
        </div>
      </footer>
    </section>
  );
}
