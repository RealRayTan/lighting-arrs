import type { NavView, StackSnapshot } from './types';

export const BRAND_LABELS: Record<string, string> = {
  apple: 'Apple TV+',
  hbo: 'HBO',
  a24: 'A24',
  disney: 'Disney & Pixar',
  netflix: 'Netflix',
  scifi: '高分科幻',
};

export const VIEW_LABELS: Record<NavView, string> = {
  discover: '首页',
  search: '片源搜索',
  downloads: '下载队列',
  engines: '引擎',
};

export function fmtBytes(n: number | undefined | null): string {
  if (!n || n <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v.toFixed(i >= 3 ? 2 : i >= 2 ? 1 : 0)} ${units[i]}`;
}

export function fmtSpeed(bps: number | undefined | null): string {
  return bps && bps > 0 ? `${fmtBytes(bps)}/s` : '0 B/s';
}

export function splitSpeed(bps: number | undefined | null): {
  value: number;
  digits: number;
  unit: string;
} {
  if (!bps || bps <= 0) return { value: 0, digits: 0, unit: 'B/s' };
  const units = ['B/s', 'KB/s', 'MB/s', 'GB/s', 'TB/s'];
  let v = bps;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  const digits = i >= 3 ? 2 : i >= 2 ? 1 : 0;
  return { value: Number(v.toFixed(digits)), digits, unit: units[i] };
}

export function fmtEta(sec: number | undefined | null): string {
  if (!sec || sec <= 0 || sec >= 8640000) return '—';
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}h ${String(m).padStart(2, '0')}m`;
  if (m > 0) return `${m}m ${String(s).padStart(2, '0')}s`;
  return `${s}s`;
}

export function mediaDirFor(status: StackSnapshot | null, isTv: boolean): string {
  const dir = isTv ? status?.tvDir : status?.moviesDir;
  return dir && dir.trim() ? dir.trim() : '默认下载目录';
}

export function taskCategoryLabel(status: StackSnapshot | null, cat?: string): string {
  if (cat === 'tv') return `剧集 → ${mediaDirFor(status, true)}`;
  if (cat === 'movies') return `电影 → ${mediaDirFor(status, false)}`;
  return cat || '默认';
}

export function taskStateLabel(raw?: string): string {
  const map: Record<string, string> = {
    metaDL: '解析元数据',
    downloading: '下载中',
    stalledDL: '等待节点',
    pausedDL: '已暂停',
    stoppedDL: '已暂停',
    pausedUP: '已完成(已停种)',
    stoppedUP: '已完成(已停种)',
    stalledUP: '已完成(待停种)',
    uploading: '校验收尾',
    checkingDL: '校验中',
    checkingUP: '校验中',
    checkingResumeData: '恢复校验',
    allocating: '分配空间',
    moving: '移入影库',
    queuedDL: '排队中',
    completed: '已入库',
    error: '异常',
    missingFiles: '文件缺失',
  };
  return (raw && map[raw]) || raw || '处理中';
}
