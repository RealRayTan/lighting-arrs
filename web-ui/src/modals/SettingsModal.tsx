import { useEffect, useState, type FormEvent } from 'react';
import { X } from 'lucide-react';
import { GlassButton } from '@/components/liquid-glass';
import { Switch } from '@/components/liquid-glass/controls/Switch';
import { GlassDialog, GlassDialogContent } from '@/components/liquid-glass/glass-dialog';
import { GlassSelect } from '@/components/liquid-glass/glass-select';
import { toast } from '@/components/liquid-glass/glass-toast';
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
      toast.success('设置已保存并热生效');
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
        dim={0.58}
        className="!w-[min(660px,calc(100vw-24px))] !max-h-[calc(100dvh-32px)] !rounded-[28px] !p-0"
      >
        <form
          onSubmit={handleSubmit}
          className="max-h-[calc(100dvh-32px)] space-y-5 overflow-y-auto rounded-[28px] bg-[#f7f8fa] p-6 text-neutral-900 dark:bg-[#111217] dark:text-[#f5f5f7] [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          <div className="flex items-start justify-between gap-3">
            <div>
              <div className="text-[11px] font-semibold tracking-[0.14em] uppercase opacity-45">
                LIGHTING-ARRS SETTINGS
              </div>
              <h2 className="mt-0.5 text-xl font-bold">控制台与引擎设置</h2>
            </div>
            <GlassButton
              size="sm"
              material="clear"
              aria-label="关闭设置"
              onClick={onClose}
              className="!size-9 !px-0"
            >
              <X className="size-4" />
            </GlassButton>
          </div>

          <div className="space-y-4 text-xs">
            <label className="block space-y-1.5">
              <span className="font-semibold">TMDB API Key（支持 v3 Key 或 v4 Bearer Token）</span>
              <input
                type="password"
                value={tmdbKey}
                onChange={(e) => setTmdbKey(e.target.value)}
                placeholder="留空保持当前 Key；输入新 Key 覆盖（输入 __CLEAR__ 清除）"
                autoComplete="off"
                className="h-10 w-full rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.06]"
              />
              <span className="block opacity-60">
                {status?.hasTmdbKey
                  ? '✓ 已配置 TMDB Key（留空保留现有 Key）'
                  : '尚未配置 TMDB Key（填入后立即解锁 4K 影院海报墙）'}
              </span>
            </label>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div className="overflow-visible">
                {/* Contract anchor: first option is embeddedRqbit */}
                <GlassSelect
                  label="下载引擎"
                  value={downloadEngine}
                  onValueChange={(v) => v && setDownloadEngine(v)}
                  className="!w-full"
                  options={[
                    {
                      value: 'embeddedRqbit',
                      label: '内置纯 Rust 引擎（librqbit · 推荐）',
                    },
                    {
                      value: 'qbittorrent',
                      label: 'qBittorrent 便携静默版（备选）',
                    },
                  ]}
                />
              </div>

              <label className="block space-y-1.5">
                <span className="font-semibold">Jellyfin API Key（可选 · 入库自动刷新海报）</span>
                <input
                  type="password"
                  value={jellyfinKey}
                  onChange={(e) => setJellyfinKey(e.target.value)}
                  placeholder="留空保持当前 Key；输入 __CLEAR__ 清除"
                  autoComplete="off"
                  className="h-12 w-full rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.06]"
                />
                <span className="block opacity-60">
                  {status?.hasJellyfinKey
                    ? '✓ 已配置 Jellyfin API Key'
                    : '未配置（可在 Jellyfin 控制台 → API 密钥创建）'}
                </span>
              </label>
            </div>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <label className="block space-y-1.5">
                <span className="font-semibold">电影入库目录（movies 分类）</span>
                <input
                  type="text"
                  value={moviesDir}
                  onChange={(e) => setMoviesDir(e.target.value)}
                  placeholder="D:\电影"
                  className="h-10 w-full rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.06]"
                />
              </label>
              <label className="block space-y-1.5">
                <span className="font-semibold">剧集入库目录（tv 分类）</span>
                <input
                  type="text"
                  value={tvDir}
                  onChange={(e) => setTvDir(e.target.value)}
                  placeholder="D:\电视剧"
                  className="h-10 w-full rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.06]"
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
                      className="space-y-1.5 rounded-xl border border-black/8 bg-white p-3 tabular-nums dark:border-white/10 dark:bg-[#181920]"
                    >
                      <div className="flex items-center justify-between">
                        <span className="font-semibold">
                          {v.root} {v.label}
                        </span>
                        <span
                          className={
                            v.criticalSpace
                              ? 'text-[#ff453a]'
                              : v.lowSpace
                                ? 'text-[#ff9f0a]'
                                : 'opacity-70'
                          }
                        >
                          剩余 <strong>{fmtBytes(v.freeBytes)}</strong> / {fmtBytes(v.totalBytes)}
                          （已用 {pct}%）
                        </span>
                      </div>
                      <div className="h-1.5 overflow-hidden rounded-full bg-black/10 dark:bg-white/12">
                        <div
                          className={`h-full rounded-full ${
                            v.criticalSpace
                              ? 'bg-[#ff453a]'
                              : v.lowSpace
                                ? 'bg-[#ff9f0a]'
                                : 'bg-neutral-800 dark:bg-white/75'
                          }`}
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <label className="block space-y-1.5">
                <span className="font-semibold">引擎目录（含 apps\prowlarr 与 config\rqbit）</span>
                <input
                  type="text"
                  value={installDir}
                  onChange={(e) => setInstallDir(e.target.value)}
                  placeholder="D:\LightingArrs"
                  className="h-10 w-full rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.06]"
                />
              </label>
              <label className="block space-y-1.5">
                <span className="font-semibold">闲置自动休眠（分钟，0 表示不休眠）</span>
                <input
                  type="number"
                  min={0}
                  max={240}
                  value={idleMins}
                  onChange={(e) => setIdleMins(e.target.value)}
                  className="h-10 w-full rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.06]"
                />
              </label>
            </div>

            <label className="block space-y-1.5">
              <span className="font-semibold">
                防 PCDN 全局上传限速（KB/s，0 表示不限速；保存即热生效）
              </span>
              <input
                type="number"
                min={0}
                max={100000}
                value={uploadLimit}
                onChange={(e) => setUploadLimit(e.target.value)}
                className="h-10 w-full rounded-xl border border-black/12 bg-white px-3.5 text-sm outline-none focus:border-sky-500 dark:border-white/14 dark:bg-white/[0.06]"
              />
            </label>

            {/* Official Liquid Glass Switch for Windows Autostart */}
            <div className="flex items-center justify-between gap-4 rounded-xl border border-black/8 bg-white px-4 py-3 overflow-visible dark:border-white/10 dark:bg-[#181920]">
              <div>
                <div className="font-semibold">Windows 开机静默自启</div>
                <div className="mt-0.5 opacity-60">
                  常驻约 2–5 MB 托盘与本地服务，后台引擎保持 0 MB 休眠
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

          <div className="flex items-center justify-end gap-3 border-t border-black/8 pt-4 overflow-visible dark:border-white/10">
            <button
              type="button"
              onClick={onClose}
              className="h-10 rounded-full px-4 text-xs font-medium opacity-70 hover:opacity-100"
            >
              取消
            </button>
            <GlassButton
              type="submit"
              size="md"
              material="tinted"
              disabled={saving}
              className="bg-[#ff5e00] text-white"
            >
              {saving ? '保存中...' : '保存并生效'}
            </GlassButton>
          </div>
        </form>
      </GlassDialogContent>
    </GlassDialog>
  );
}
