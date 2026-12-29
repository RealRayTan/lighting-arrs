import { useEffect, useState, type FormEvent } from 'react';
import { Loader2, X } from 'lucide-react';
import { GlassButton } from '@/components/liquid-glass';
import { Switch } from '@/components/liquid-glass/controls/Switch';
import { GlassDialog, GlassDialogContent } from '@/components/liquid-glass/glass-dialog';
import { GlassSelect } from '@/components/liquid-glass/glass-select';
import { toast } from '@/components/liquid-glass/glass-toast';
import { ZhHeading } from '@/components/shared/ZhHeading';
import { apiJson } from '@/lib/api';
import { fmtBytes } from '@/lib/format';
import type { DiskSummary, StackSnapshot } from '@/lib/types';

export interface SettingsModalProps {
  open: boolean;
  status: StackSnapshot | null;
  disk: DiskSummary | null | undefined;
  isDark: boolean;
  onClose: () => void;
  onSaved: () => Promise<void>;
}

export function SettingsModal({
  open,
  status,
  disk,
  isDark,
  onClose,
  onSaved,
}: SettingsModalProps) {
  const [tmdbKey, setTmdbKey] = useState('');
  const [jellyfinKey, setJellyfinKey] = useState('');
  const [downloadEngine, setDownloadEngine] = useState('embeddedRqbit');
  const [moviesDir, setMoviesDir] = useState('');
  const [tvDir, setTvDir] = useState('');
  const [installDir, setInstallDir] = useState('D:\\LightingArrs');
  const [idleMins, setIdleMins] = useState('15');
  const [uploadLimit, setUploadLimit] = useState('2048');
  const [autostart, setAutostart] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open || !status) return;
    setTmdbKey('');
    setJellyfinKey('');
    setDownloadEngine(status.downloadEngine || 'embeddedRqbit');
    setMoviesDir(status.moviesDir || '');
    setTvDir(status.tvDir || '');
    setInstallDir(status.installDir || 'D:\\LightingArrs');
    setIdleMins(String(status.idleSleepMins ?? 15));
    setUploadLimit(String(status.uploadLimitKB ?? status.uploadLimitKb ?? 2048));
    setAutostart(!!status.autostartEnabled);
  }, [open, status]);

  const handleSubmit = async (ev: FormEvent) => {
    ev.preventDefault();
    setSaving(true);
    try {
      await apiJson('/api/settings', {
        method: 'POST',
        body: JSON.stringify({
          installDir: installDir.trim(),
          moviesDir: moviesDir.trim(),
          tvDir: tvDir.trim(),
          tmdbApiKey: tmdbKey.trim(),
          jellyfinApiKey: jellyfinKey.trim(),
          downloadEngine,
          idleSleepMins: Number(idleMins) || 0,
          uploadLimitKB: Math.max(0, Number(uploadLimit) || 0),
        }),
      });
      await apiJson('/api/autostart', {
        method: 'POST',
        body: JSON.stringify({ enabled: autostart }),
      });
      toast.success('设置已保存');
      onClose();
      await onSaved();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const volumes = disk?.volumes || status?.disk?.volumes || [];

  return (
    <GlassDialog open={open} onOpenChange={(v) => !v && onClose()}>
      <GlassDialogContent
        dim={0.54}
        tint={isDark ? 0.72 : 0.84}
        blur={16}
        optics={{
          borderAlpha: isDark ? 0.22 : 0.12,
          borderWidth: 0.75,
          dark: { tintColor: '#12141b', borderColor: '#ffffff', borderAlpha: 0.22 },
        }}
        className="!w-[min(660px,calc(100vw-24px))] !max-h-[calc(100dvh-32px)] !rounded-[28px] !p-0"
      >
        <form
          onSubmit={handleSubmit}
          className="relative z-10 max-h-[calc(100dvh-32px)] space-y-6 overflow-y-auto overscroll-contain rounded-[28px] p-6 text-neutral-900 dark:text-[#f5f5f7] [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          <div className="flex items-center justify-between gap-3">
            <ZhHeading as="h2" text="设置" className="text-xl font-semibold" />
            <GlassButton
              size="sm"
              material="tinted"
              aria-label="关闭设置"
              onClick={onClose}
              className="!size-9 !px-0 bg-black/[0.07] text-neutral-800 dark:bg-white/12 dark:text-white"
            >
              <X className="size-4" strokeWidth={2.25} />
            </GlassButton>
          </div>

          {/* Grouped by proximity: tight within fields (6px), medium within group (14px), generous between groups (24px), zero extra dividers */}
          <div className="space-y-6 text-xs">
            {/* Group 1: Metadata & Media Server APIs */}
            <div className="space-y-3.5">
              <label className="block">
                <span className="mb-1.5 block font-semibold">TMDB API Key</span>
                <input
                  type="password"
                  value={tmdbKey}
                  onChange={(e) => setTmdbKey(e.target.value)}
                  placeholder="输入新 Key 覆盖，或输入 __CLEAR__ 清除"
                  autoComplete="off"
                  className="h-10 w-full rounded-xl border border-black/12 bg-white/75 px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.07]"
                />
                <span className="mt-1 block min-h-[1rem] opacity-65">
                  {status?.hasTmdbKey
                    ? '✓ 已配置（支持 v3 Key 或 v4 Token，留空不变）'
                    : '未配置（支持 v3 Key 或 v4 Token）'}
                </span>
              </label>

              <label className="block">
                <span className="mb-1.5 block font-semibold">Jellyfin API Key（可选）</span>
                <input
                  type="password"
                  value={jellyfinKey}
                  onChange={(e) => setJellyfinKey(e.target.value)}
                  placeholder="输入新 Key 覆盖，或输入 __CLEAR__ 清除"
                  autoComplete="off"
                  className="h-10 w-full rounded-xl border border-black/12 bg-white/75 px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.07]"
                />
                <span className="mt-1 block min-h-[1rem] opacity-65">
                  {status?.hasJellyfinKey
                    ? '✓ 已配置，入库后自动刷新媒体库'
                    : '未配置（用于入库后自动刷新媒体库）'}
                </span>
              </label>
            </div>

            {/* Group 2: Download Engine & Storage Directories (uniform h-10 rounded-xl geometry) */}
            <div className="space-y-3.5">
              <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
                <div className="overflow-visible">
                  {/* Contract anchor: first option is embeddedRqbit */}
                  <GlassSelect
                    variant="field"
                    label="下载引擎"
                    value={downloadEngine}
                    onValueChange={(v) => v && setDownloadEngine(v)}
                    className="!w-full"
                    options={[
                      {
                        value: 'embeddedRqbit',
                        label: '内置引擎（librqbit · 推荐）',
                      },
                      {
                        value: 'qbittorrent',
                        label: 'qBittorrent 便携版',
                      },
                    ]}
                  />
                </div>

                <label className="flex flex-col gap-1.5">
                  <span className="block font-semibold">引擎数据目录</span>
                  <input
                    type="text"
                    value={installDir}
                    onChange={(e) => setInstallDir(e.target.value)}
                    placeholder="D:\LightingArrs"
                    className="h-10 w-full rounded-xl border border-black/12 bg-white/75 px-3.5 font-mono text-[13px] outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.07]"
                  />
                </label>
              </div>

              <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
                <label className="flex flex-col gap-1.5">
                  <span className="block font-semibold">电影目录</span>
                  <input
                    type="text"
                    value={moviesDir}
                    onChange={(e) => setMoviesDir(e.target.value)}
                    placeholder="D:\电影"
                    className="h-10 w-full rounded-xl border border-black/12 bg-white/75 px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.07]"
                  />
                </label>
                <label className="flex flex-col gap-1.5">
                  <span className="block font-semibold">剧集目录</span>
                  <input
                    type="text"
                    value={tvDir}
                    onChange={(e) => setTvDir(e.target.value)}
                    placeholder="D:\电视剧"
                    className="h-10 w-full rounded-xl border border-black/12 bg-white/75 px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.07]"
                  />
                </label>
              </div>

              {volumes.length > 0 && (
                <div className="space-y-2">
                  {volumes.map((v) => {
                    const pct = Math.min(100, Math.max(2, Math.round(v.usedPercent || 0)));
                    return (
                      <div
                        key={v.root}
                        className="space-y-1.5 rounded-xl bg-black/[0.045] p-3 tabular-nums dark:bg-white/[0.06]"
                      >
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <span className="font-semibold">
                            {v.root} {v.label}
                          </span>
                          <span
                            className={
                              v.criticalSpace
                                ? 'text-[#ff453a]'
                                : v.lowSpace
                                  ? 'text-[#ff9f0a]'
                                  : 'opacity-75'
                            }
                          >
                            剩余 <strong className="whitespace-nowrap">{fmtBytes(v.freeBytes)}</strong> /{' '}
                            <span className="whitespace-nowrap">{fmtBytes(v.totalBytes)}</span>（已用{' '}
                            {pct}%）
                          </span>
                        </div>
                        <div className="h-1.5 overflow-hidden rounded-full bg-black/10 dark:bg-white/14">
                          <div
                            className={`h-full rounded-full ${
                              v.criticalSpace
                                ? 'bg-[#ff453a]'
                                : v.lowSpace
                                  ? 'bg-[#ff9f0a]'
                                  : 'bg-neutral-800 dark:bg-white/80'
                            }`}
                            style={{ width: `${pct}%` }}
                          />
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Group 3: Sleep Governance, Upload Cap & System Autostart */}
            <div className="space-y-3.5">
              <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
                <label className="flex flex-col gap-1.5">
                  <span className="block font-semibold">
                    闲置自动休眠（分钟，0 表示不休眠）
                  </span>
                  <input
                    type="number"
                    min={0}
                    max={240}
                    value={idleMins}
                    onChange={(e) => setIdleMins(e.target.value)}
                    className="h-10 w-full rounded-xl border border-black/12 bg-white/75 px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.07]"
                  />
                </label>
                <label className="flex flex-col gap-1.5">
                  <span className="block font-semibold">
                    全局上传限速（KB/s，0 不限速）
                  </span>
                  <input
                    type="number"
                    min={0}
                    max={100000}
                    value={uploadLimit}
                    onChange={(e) => setUploadLimit(e.target.value)}
                    className="h-10 w-full rounded-xl border border-black/12 bg-white/75 px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.07]"
                  />
                </label>
              </div>

              {/* Official Liquid Glass Switch for Windows Autostart (pale fill only, no box-in-box border) */}
              <div className="flex items-center justify-between gap-4 rounded-xl bg-black/[0.045] px-4 py-3 overflow-visible dark:bg-white/[0.06]">
                <div>
                  <div className="font-semibold">开机自启</div>
                  <div className="mt-1 opacity-65">
                    随系统启动至托盘，后台引擎按需唤醒
                  </div>
                </div>
                <Switch
                  checked={autostart}
                  onChange={setAutostart}
                  label=""
                  theme={isDark ? 'dark' : 'light'}
                  color="#30d158"
                  size="md"
                />
              </div>
            </div>
          </div>

          <div className="flex items-center justify-end gap-3 pt-2 overflow-visible">
            <button
              type="button"
              onClick={onClose}
              className="h-10 rounded-full px-4 text-xs font-medium whitespace-nowrap opacity-70 hover:opacity-100"
            >
              取消
            </button>
            <GlassButton
              type="submit"
              size="md"
              material="tinted"
              disabled={saving}
              aria-busy={saving}
              aria-label={saving ? '正在保存设置' : '保存设置'}
              className="min-w-[5.25rem] bg-[#ff5e00] text-white"
            >
              {saving ? <Loader2 className="size-4 animate-spin" /> : '保存'}
            </GlassButton>
          </div>
        </form>
      </GlassDialogContent>
    </GlassDialog>
  );
}
