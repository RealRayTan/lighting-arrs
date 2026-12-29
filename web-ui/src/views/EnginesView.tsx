import { useCallback, useEffect, useState } from 'react';
import { ExternalLink, RefreshCw, ShieldCheck, Trash2 } from 'lucide-react';
import {
  GlassActionButton,
  GlassButton,
  GlassSlideToConfirm,
  GlassTabs,
} from '@/components/liquid-glass';
import { toast } from '@/components/liquid-glass/glass-toast';
import { ZhHeading } from '@/components/shared/ZhHeading';
import { useLogStream } from '@/hooks/useAppState';
import { apiJson } from '@/lib/api';
import type { BootstrapStatus, NetworkAudit, StackSnapshot } from '@/lib/types';

export interface EnginesViewProps {
  active: boolean;
  status: StackSnapshot | null;
  onRefreshStatus: () => void;
  onGoDownloads: () => void;
  onOpenSettings: () => void;
}

export function EnginesView({
  active,
  status,
  onRefreshStatus,
  onGoDownloads,
  onOpenSettings,
}: EnginesViewProps) {
  const [nicAudit, setNicAudit] = useState<NetworkAudit | null>(null);
  const [nicError, setNicError] = useState<string | null>(null);
  const [bootstrapDir, setBootstrapDir] = useState('');
  const [bootstrapStatus, setBootstrapStatus] = useState<BootstrapStatus | null>(null);
  const [logService, setLogService] = useState<'prowlarr' | 'qbittorrent'>('prowlarr');

  const { lines, live, refresh: refreshLogs, clear: clearLogs } = useLogStream(logService, active);

  const isEmbedded = (status?.downloadEngine || 'embeddedRqbit') === 'embeddedRqbit';

  useEffect(() => {
    if (status?.installDir && !bootstrapDir) {
      setBootstrapDir(status.installDir);
    }
  }, [status?.installDir, bootstrapDir]);

  const loadAdapters = useCallback(async () => {
    setNicError(null);
    try {
      const audit = await apiJson<NetworkAudit>('/api/network/adapters');
      setNicAudit(audit);
    } catch (e) {
      setNicError((e as Error).message);
    }
  }, []);

  const pollBootstrap = useCallback(async () => {
    try {
      const st = await apiJson<BootstrapStatus>('/api/bootstrap/status');
      setBootstrapStatus(st);
      if (st.phase === 'done') {
        toast.success('便携引擎部署完成');
        onRefreshStatus();
        loadAdapters();
      }
      return st;
    } catch {
      return null;
    }
  }, [onRefreshStatus, loadAdapters]);

  useEffect(() => {
    if (!active) return;
    onRefreshStatus();
    loadAdapters();
    pollBootstrap();
  }, [active, onRefreshStatus, loadAdapters, pollBootstrap]);

  useEffect(() => {
    if (!active || bootstrapStatus?.phase !== 'running') return;
    const timer = window.setInterval(pollBootstrap, 1100);
    return () => window.clearInterval(timer);
  }, [active, bootstrapStatus?.phase, pollBootstrap]);

  const bindNic = async (ifaceName: string | null) => {
    try {
      const res = await apiJson<{ message?: string }>('/api/network/bind-qb', {
        method: 'POST',
        body: JSON.stringify({ interface: ifaceName }),
      });
      toast.success(res.message || '已绑定物理网卡');
      onRefreshStatus();
      loadAdapters();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const fixPosix = async () => {
    try {
      const res = await apiJson<{ message?: string }>('/api/fix-posix', { method: 'POST' });
      toast.success(res.message || '已修复 Posix IO');
      onRefreshStatus();
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const serviceAction = async (id: string, act: string) => {
    try {
      await apiJson(`/api/services/${id}/${act}`, { method: 'POST' });
      toast.success(`${id} 操作已下发`);
      window.setTimeout(onRefreshStatus, 700);
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const openWebui = async (id: string, url: string, running: boolean) => {
    if (running) {
      window.open(url, '_blank', 'noopener,noreferrer');
      return;
    }
    toast.info(`正在唤醒 ${id}（约 1–3 秒）...`);
    try {
      await apiJson(`/api/services/${id}/wake`, { method: 'POST' });
      onRefreshStatus();
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (e) {
      toast.error(`唤醒失败: ${(e as Error).message}`);
    }
  };

  const missingBootstrap = isEmbedded
    ? !status?.prowlarrInstalled
    : !status?.prowlarrInstalled || !status?.qbInstalled || !status?.qbIniReady;
  const showBootstrap =
    missingBootstrap || (bootstrapStatus && bootstrapStatus.phase !== 'idle');

  const descMap: Record<string, string> = {
    prowlarr: '种子聚合索引器，按需启动，闲置自动休眠',
    qbittorrent: isEmbedded
      ? '内置 BT 引擎，下载完成后自动停种并移入媒体库'
      : '便携版 BT 下载引擎，下载完成后自动停种',
  };

  const anyRunning = (status?.services || []).some(
    (s) => s.state?.kind === 'running' || s.state?.kind === 'starting',
  );

  return (
    <section className="mx-auto max-w-[1240px] space-y-5 px-5 pt-22 pb-20 sm:px-8">
      {/* Header + Single State-Aware SlideToConfirm (Sleep when any running, Wake when all sleeping) */}
      <div className="flex flex-wrap items-end justify-between gap-4">
        <ZhHeading as="h1" text="引擎" className="text-3xl font-semibold tracking-tight" />

        <div className="w-[260px] shrink-0 overflow-visible">
          <GlassSlideToConfirm
            key={anyRunning ? 'sleep-all' : 'wake-all'}
            mirror
            shimmer={false}
            size="md"
            pendingLabel={anyRunning ? '正在休眠...' : '正在启动...'}
            successLabel={anyRunning ? '已休眠' : '已启动'}
            resetAfter={1800}
            fillClassName={anyRunning ? 'bg-sky-500 text-white' : 'bg-[#ff5e00] text-white'}
            className="w-full text-neutral-700 dark:text-neutral-200"
            onConfirm={async () => {
              if (anyRunning) {
                await apiJson('/api/services/all/stop', { method: 'POST' });
                toast.success('已休眠全部引擎');
              } else {
                await apiJson('/api/services/all/start', { method: 'POST' });
                toast.success('正在启动引擎...');
              }
              window.setTimeout(onRefreshStatus, 1000);
            }}
          >
            {anyRunning ? '滑动休眠全部' : '滑动启动全部'}
          </GlassSlideToConfirm>
        </div>
      </div>

      {/* Warnings Stack */}
      {status?.warnings && status.warnings.length > 0 && (
        <div className="space-y-2">
          {status.warnings.map((w, i) => (
            <div
              key={i}
              className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-amber-500/35 bg-amber-500/12 px-4 py-3 text-xs font-medium text-amber-700 dark:text-[#ff9f0a]"
            >
              <span>⚠ {w}</span>
              {w.includes('DiskIOType') && (
                <GlassButton size="sm" material="tinted" className="bg-amber-500 text-white" onClick={fixPosix}>
                  一键修复 Posix IO
                </GlassButton>
              )}
              {w.includes('物理网卡') && (
                <GlassButton size="sm" material="tinted" className="bg-amber-500 text-white" onClick={() => bindNic(null)}>
                  一键绑定物理网卡
                </GlassButton>
              )}
            </div>
          ))}
        </div>
      )}

      {/* Portable Bootstrapper Card */}
      {showBootstrap && (
        <section className="space-y-4 rounded-3xl border border-black/10 bg-white p-6 dark:border-white/10 dark:bg-[#14151a]">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
              <ZhHeading
                as="h2"
                text={
                  isEmbedded
                    ? '安装便携版 Prowlarr'
                    : '安装便携版 Prowlarr 与 qBittorrent'
                }
                className="text-lg font-semibold"
              />
              <p className="mt-1 text-xs opacity-65">
                {isEmbedded
                  ? '内置 BT 引擎已就绪，此操作将下载 Prowlarr 并写入默认配置。'
                  : '自动下载便携包并写入默认网络与限速配置。'}
              </p>
            </div>
            <div className="flex flex-wrap gap-1.5 text-xs">
              <span
                className={`rounded-md px-2.5 py-1 font-semibold ${
                  status?.prowlarrInstalled
                    ? 'bg-emerald-500/15 text-emerald-600 dark:text-[#30d158]'
                    : 'bg-black/8 opacity-65 dark:bg-white/10'
                }`}
              >
                {status?.prowlarrInstalled ? '✓' : '○'} Prowlarr
              </span>
              {isEmbedded ? (
                <span className="rounded-md bg-emerald-500/15 px-2.5 py-1 font-semibold text-emerald-600 dark:text-[#30d158]">
                  ✓ 内置 BT 引擎
                </span>
              ) : (
                <>
                  <span
                    className={`rounded-md px-2.5 py-1 font-semibold ${
                      status?.qbInstalled
                        ? 'bg-emerald-500/15 text-emerald-600 dark:text-[#30d158]'
                        : 'bg-black/8 opacity-65 dark:bg-white/10'
                    }`}
                  >
                    {status?.qbInstalled ? '✓' : '○'} qBittorrent
                  </span>
                  <span
                    className={`rounded-md px-2.5 py-1 font-semibold ${
                      status?.qbIniReady
                        ? 'bg-emerald-500/15 text-emerald-600 dark:text-[#30d158]'
                        : 'bg-black/8 opacity-65 dark:bg-white/10'
                    }`}
                  >
                    {status?.qbIniReady ? '✓' : '○'} qB 便携配置
                  </span>
                </>
              )}
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-3 overflow-visible">
            <input
              type="text"
              value={bootstrapDir}
              onChange={(e) => setBootstrapDir(e.target.value)}
              placeholder="D:\LightingArrs"
              className="h-10 min-w-[220px] flex-1 rounded-xl border border-black/12 bg-black/[0.03] px-3.5 text-sm outline-none dark:border-white/15 dark:bg-white/[0.06]"
            />
            <GlassActionButton
              size="md"
              material="tinted"
              className="bg-[#ff5e00] text-white"
              pendingLabel="安装中"
              successLabel="已开始安装"
              resetAfter={2000}
              disabled={bootstrapStatus?.phase === 'running'}
              onAction={async () => {
                await apiJson('/api/bootstrap/install', {
                  method: 'POST',
                  body: JSON.stringify({
                    installDir: bootstrapDir.trim() || null,
                    prowlarr: true,
                    qbittorrent: !isEmbedded,
                  }),
                });
                toast.success('已开始安装便携引擎');
                await pollBootstrap();
              }}
            >
              开始安装
            </GlassActionButton>
          </div>

          {bootstrapStatus && bootstrapStatus.phase !== 'idle' && (
            <div className="space-y-2">
              <div className="h-1.5 overflow-hidden rounded-full bg-black/10 dark:bg-white/12">
                <div
                  className="h-full rounded-full bg-sky-500 transition-all duration-300"
                  style={{ width: `${bootstrapStatus.percent || 0}%` }}
                />
              </div>
              <div className="flex justify-between text-xs opacity-65">
                <span>
                  {bootstrapStatus.step} · {bootstrapStatus.message}
                </span>
                <span>{bootstrapStatus.percent || 0}%</span>
              </div>
              {bootstrapStatus.logs && bootstrapStatus.logs.length > 0 && (
                <pre className="max-h-32 overflow-auto rounded-xl border border-black/8 bg-[#050507] p-3 font-mono text-xs text-neutral-300 dark:border-white/10">
                  {bootstrapStatus.logs.join('\n')}
                </pre>
              )}
            </div>
          )}
        </section>
      )}

      {/* Engine Status Cards */}
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
        {(status?.services || []).map((s) => {
          const kind = s.state?.kind || 'stopped';
          const isUp = kind === 'running' || kind === 'starting';
          const isEmbeddedCard = isEmbedded && s.id === 'qbittorrent';
          const stateLabel =
            kind === 'running'
              ? '运行中'
              : kind === 'starting'
                ? '启动中...'
                : kind === 'stopping'
                  ? '休眠中...'
                  : kind === 'sleeping'
                    ? '已休眠'
                    : kind === 'crashed'
                      ? '异常退出'
                      : '已停止';

          return (
            <article
              key={s.id}
              className="flex flex-col justify-between gap-4 rounded-3xl border border-black/10 bg-white p-5 dark:border-white/10 dark:bg-[#14151a]"
            >
              <div className="space-y-2.5">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-base font-bold">
                    <span
                      className={`size-2 rounded-full ${
                        kind === 'running'
                          ? 'bg-[#30d158]'
                          : kind === 'starting'
                            ? 'bg-[#ff9f0a]'
                            : kind === 'crashed'
                              ? 'bg-[#ff453a]'
                              : kind === 'sleeping'
                                ? 'bg-sky-400'
                                : 'bg-neutral-400'
                      }`}
                    />
                    <span>{s.name}</span>
                  </div>
                  <span className="rounded-md bg-black/6 px-2 py-0.5 text-[11px] font-semibold dark:bg-white/10">
                    {stateLabel}
                  </span>
                </div>
                <p className="text-xs leading-relaxed opacity-65">{descMap[s.id] || ''}</p>
                <dl className="grid grid-cols-3 gap-x-3 gap-y-2 pt-1 text-xs tabular-nums">
                  {isEmbeddedCard ? (
                    <>
                      <div className="min-w-0">
                        <dt className="text-[11px] opacity-50">模式</dt>
                        <dd className="truncate font-semibold">内置</dd>
                      </div>
                      <div className="min-w-0">
                        <dt className="text-[11px] opacity-50">网卡</dt>
                        <dd className="truncate font-semibold" title={status?.qbBoundNic || '自动'}>
                          {status?.qbBoundNic || '自动'}
                        </dd>
                      </div>
                    </>
                  ) : (
                    <>
                      <div className="min-w-0">
                        <dt className="text-[11px] opacity-50">端口</dt>
                        <dd className="truncate font-mono font-semibold">:{s.port}</dd>
                      </div>
                      <div className="min-w-0">
                        <dt className="text-[11px] opacity-50">PID</dt>
                        <dd className="truncate font-mono font-semibold">{s.pid ?? '—'}</dd>
                      </div>
                    </>
                  )}
                  <div className="min-w-0">
                    <dt className="text-[11px] opacity-50">自动休眠</dt>
                    <dd className="truncate font-semibold">
                      {status && status.idleSleepMins > 0 ? `${status.idleSleepMins} 分钟` : '已关闭'}
                    </dd>
                  </div>
                </dl>
              </div>

              <div className="flex flex-wrap items-center gap-2 overflow-visible">
                {isUp ? (
                  <>
                    <GlassButton
                      size="sm"
                      material="tinted"
                      className="min-w-[5.25rem] bg-neutral-900 text-white dark:bg-[#2a2d36] dark:text-white"
                      onClick={() => serviceAction(s.id, 'sleep')}
                    >
                      立即休眠
                    </GlassButton>
                    <button
                      type="button"
                      onClick={() => serviceAction(s.id, 'restart')}
                      className="h-8 rounded-full px-3 text-xs font-medium whitespace-nowrap opacity-70 hover:bg-black/6 hover:opacity-100 dark:hover:bg-white/10"
                    >
                      重启
                    </button>
                  </>
                ) : (
                  <GlassButton
                    size="sm"
                    material="tinted"
                    className="min-w-[5.25rem] bg-[#ff5e00] text-white"
                    onClick={() => serviceAction(s.id, 'start')}
                  >
                    启动
                  </GlassButton>
                )}

                {isEmbeddedCard ? (
                  <button
                    type="button"
                    onClick={onGoDownloads}
                    className="h-8 rounded-full px-3 text-xs font-medium whitespace-nowrap opacity-70 hover:bg-black/6 hover:opacity-100 dark:hover:bg-white/10"
                  >
                    查看下载队列 →
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => openWebui(s.id, s.webuiUrl, kind === 'running')}
                    className="inline-flex h-8 items-center gap-1 rounded-full px-3 text-xs font-medium whitespace-nowrap opacity-70 hover:bg-black/6 hover:opacity-100 dark:hover:bg-white/10"
                  >
                    {kind === 'running' ? '打开原版 WebUI' : '唤醒并打开 WebUI'}
                    <ExternalLink className="size-3" />
                  </button>
                )}
              </div>
            </article>
          );
        })}

        {/* Local Media Server Card */}
        <article className="flex flex-col justify-between gap-4 rounded-3xl border border-black/10 bg-white p-5 dark:border-white/10 dark:bg-[#14151a]">
          <div className="space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-base font-bold">
                <span
                  className={`size-2 rounded-full ${
                    status?.mediaServerOnline ? 'bg-[#30d158]' : 'bg-neutral-400'
                  }`}
                />
                <span>媒体库目录</span>
              </div>
              <span className="rounded-md bg-black/6 px-2 py-0.5 text-[11px] font-semibold dark:bg-white/10">
                {status?.mediaServerName || 'Jellyfin'}{' '}
                {status?.mediaServerOnline ? '在线' : '未检测'}
              </span>
            </div>
            <p className="text-xs leading-relaxed opacity-65">
              下载完成后自动归档入库，支持刷新媒体库
            </p>
            <dl className="grid grid-cols-2 gap-x-3 gap-y-2 pt-1 text-xs">
              <div className="min-w-0">
                <dt className="text-[11px] opacity-50">电影目录</dt>
                <dd className="truncate font-semibold" title={status?.moviesDir || '未设置'}>
                  {status?.moviesDir || '未设置'}
                </dd>
              </div>
              <div className="min-w-0">
                <dt className="text-[11px] opacity-50">剧集目录</dt>
                <dd className="truncate font-semibold" title={status?.tvDir || '未设置'}>
                  {status?.tvDir || '未设置'}
                </dd>
              </div>
            </dl>
          </div>

          <div className="flex flex-wrap items-center gap-2 overflow-visible">
            <GlassButton
              asChild
              size="sm"
              material="tinted"
              className="bg-neutral-900 text-white dark:bg-[#2a2d36] dark:text-white"
            >
              <a
                href={status?.mediaServerUrl || 'http://127.0.0.1:8096'}
                target="_blank"
                rel="noreferrer"
              >
                打开 {status?.mediaServerName || 'Jellyfin'} ↗
              </a>
            </GlassButton>
            <button
              type="button"
              onClick={onOpenSettings}
              className="h-8 rounded-full px-3 text-xs font-medium whitespace-nowrap opacity-70 hover:bg-black/6 hover:opacity-100 dark:hover:bg-white/10"
            >
              修改目录与限速
            </button>
          </div>
        </article>
      </div>

      {/* Physical NIC Anti-TUN Binding Section (flattened plane — hairline rows, no boxed virtual sub-cards) */}
      <section className="space-y-4 border-t border-black/8 pt-7 dark:border-white/10">
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div>
            <ZhHeading as="h2" text="网卡绑定" className="text-lg font-semibold" />
            <p className="mt-0.5 text-xs opacity-65">
              {nicError ? (
                <span className="text-red-500">网卡探测失败：{nicError}</span>
              ) : nicAudit ? (
                <>
                  当前绑定：
                  <strong
                    className={
                      nicAudit.boundInterface
                        ? 'text-emerald-600 dark:text-[#30d158]'
                        : 'text-amber-600 dark:text-[#ff9f0a]'
                    }
                  >
                    {nicAudit.boundInterface || '未限定网卡（全部接口）'}
                  </strong>
                  {nicAudit.proxyTunDetected ? ' · 检测到代理 TUN 虚拟网卡，已隔离物理出口' : ' · 绑定物理网卡以绕过代理虚拟网卡'}
                </>
              ) : (
                '正在探测本机活动网卡...'
              )}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2 overflow-visible">
            <button
              type="button"
              onClick={loadAdapters}
              className="inline-flex h-8 items-center gap-1.5 rounded-full px-3 text-xs font-medium whitespace-nowrap opacity-75 transition-opacity hover:bg-black/6 hover:opacity-100 dark:hover:bg-white/10"
            >
              <RefreshCw className="size-3.5" />
              重新扫描
            </button>
            <GlassButton
              size="sm"
              material="tinted"
              disabled={!nicAudit?.recommendedInterface}
              className="bg-emerald-600 text-white"
              icon={<ShieldCheck className="size-3.5" />}
              iconPosition="start"
              onClick={() => bindNic(null)}
            >
              {nicAudit?.recommendedInterface
                ? `绑定推荐网卡 (${nicAudit.recommendedInterface})`
                : '未检测到推荐网卡'}
            </GlassButton>
          </div>
        </div>

        <div className="min-h-[144px] divide-y divide-black/7 border-t border-black/7 dark:divide-white/8 dark:border-white/8">
          {!nicAudit && !nicError ? (
            [0, 1, 2].map((i) => (
              <div key={i} className="flex items-center justify-between gap-3 py-3 text-xs">
                <div className="flex items-center gap-3">
                  <span className="size-2 rounded-full bg-black/10 dark:bg-white/12" />
                  <span className="h-3.5 w-44 animate-pulse rounded bg-black/8 dark:bg-white/10" />
                </div>
                <span className="h-5 w-20 animate-pulse rounded-md bg-black/8 dark:bg-white/10" />
              </div>
            ))
          ) : (
            (nicAudit?.adapters || []).map((a) => {
              const isBound =
                !!nicAudit?.boundInterface &&
                (nicAudit.boundInterface.toLowerCase() === a.friendlyName.toLowerCase() ||
                  nicAudit.boundInterface.toLowerCase() === a.id.toLowerCase());
              return (
                <div
                  key={a.id}
                  className={`flex flex-wrap items-center justify-between gap-3 py-3 text-xs ${
                    a.isVirtual ? 'opacity-60' : ''
                  }`}
                >
                  <div className="flex min-w-0 flex-1 items-center gap-3">
                    <span
                      className={`size-2 shrink-0 rounded-full ${
                        isBound
                          ? 'bg-[#30d158]'
                          : a.isVirtual
                            ? 'bg-neutral-400/60'
                            : 'bg-sky-400'
                      }`}
                    />
                    <div className="flex min-w-0 flex-1 items-baseline gap-x-2.5">
                      <span className="shrink-0 font-semibold text-neutral-900 dark:text-white">
                        {a.friendlyName}
                      </span>
                      <span className="min-w-0 truncate opacity-65" title={a.description || a.id}>
                        {a.description || a.id}
                      </span>
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-4 tabular-nums">
                    <span className="min-w-[8ch] text-right whitespace-nowrap opacity-65">
                      {a.linkSpeedMbps > 0 ? `${a.linkSpeedMbps} Mbps` : '速率未知'}
                    </span>
                    {!isBound && !a.isVirtual && (
                      <button
                        type="button"
                        onClick={() => bindNic(a.friendlyName)}
                        className="font-semibold whitespace-nowrap text-sky-600 hover:underline dark:text-sky-400"
                      >
                        绑定此网卡
                      </button>
                    )}
                    <span
                      className={`inline-flex min-w-[4.75rem] justify-center rounded-md px-2 py-0.5 text-[11px] font-semibold whitespace-nowrap ${
                        isBound
                          ? 'bg-emerald-500/16 text-emerald-700 dark:text-[#30d158]'
                          : a.recommended
                            ? 'bg-sky-500/14 text-sky-700 dark:text-sky-300'
                            : a.isVirtual
                              ? 'bg-red-500/12 text-red-600 dark:text-[#ff453a]'
                              : 'bg-black/6 dark:bg-white/10'
                      }`}
                    >
                      {isBound ? '已绑定' : a.recommended ? '推荐物理网卡' : a.isVirtual ? '虚拟 / TUN' : '物理网卡'}
                    </span>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </section>

      {/* SSE Live Log Section (flattened plane — no outer card wrapping terminal box) */}
      <section className="space-y-3 border-t border-black/8 pt-7 dark:border-white/10">
        <div className="flex flex-wrap items-center justify-between gap-3 overflow-visible">
          <GlassTabs<'prowlarr' | 'qbittorrent'>
            aria-label="选择引擎日志"
            size="sm"
            value={logService}
            onValueChange={setLogService}
            highlightClassName="bg-white shadow-sm dark:bg-[#2a2d36]"
            options={[
              { value: 'prowlarr', label: 'Prowlarr 日志' },
              {
                value: 'qbittorrent',
                label: isEmbedded ? '内置引擎日志' : 'qBittorrent 日志',
              },
            ]}
          />

          <div className="flex items-center gap-2 text-xs">
            {live && (
              <span className="inline-flex h-7 items-center gap-1.5 rounded-full border border-black/10 bg-black/[0.03] px-2.5 opacity-75 dark:border-white/12 dark:bg-white/[0.05]">
                <span className="size-1.5 rounded-full bg-[#30d158]" />
                实时流
              </span>
            )}
            <button
              type="button"
              onClick={async () => {
                try {
                  await clearLogs();
                  toast.success('已清空当前引擎日志');
                } catch (e) {
                  toast.error((e as Error).message);
                }
              }}
              className="inline-flex h-7 items-center gap-1 rounded-full px-2.5 whitespace-nowrap opacity-70 hover:bg-black/6 hover:opacity-100 dark:hover:bg-white/10"
            >
              <Trash2 className="size-3" />
              清空
            </button>
            <button
              type="button"
              onClick={refreshLogs}
              className="h-7 rounded-full px-2.5 whitespace-nowrap opacity-70 hover:bg-black/6 hover:opacity-100 dark:hover:bg-white/10"
            >
              刷新
            </button>
          </div>
        </div>

        <pre className="max-h-72 overflow-auto rounded-2xl border border-black/10 bg-[#e9ecf2]/85 p-4 font-mono text-xs leading-relaxed whitespace-pre-wrap [overflow-wrap:anywhere] text-neutral-800 dark:border-white/10 dark:bg-[#0b0c10] dark:text-neutral-300">
          {lines.length > 0 ? lines.join('\n') : '暂无日志'}
        </pre>
      </section>
    </section>
  );
}
