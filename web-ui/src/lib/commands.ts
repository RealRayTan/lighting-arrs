export interface SpotlightCommand {
  id: string;
  icon: string;
  title: string;
  meta: string;
  keys: string;
  run: () => void | Promise<void>;
}

export interface CommandHandlers {
  onGoDownloads: () => void;
  onGoEngines: () => void;
  onOpenSettings: () => void;
  onPauseAll: () => Promise<void>;
  onResumeAll: () => Promise<void>;
  onSetUploadCap: (kb: number) => Promise<void>;
  onSleepAll: () => Promise<void>;
  onWakeDownloadEngine: () => Promise<void>;
}

export function buildSpotlightCommands(h: CommandHandlers): SpotlightCommand[] {
  return [
    {
      id: 'go-downloads',
      icon: '↓',
      title: '打开下载队列',
      meta: '查看下载进度、速率与磁盘余量',
      keys: '下载 队列 downloads queue 速度 进度',
      run: h.onGoDownloads,
    },
    {
      id: 'pause-all',
      icon: '⏸',
      title: '暂停全部任务',
      meta: '暂停当前队列中的所有任务',
      keys: '暂停 全部 pause stop',
      run: h.onPauseAll,
    },
    {
      id: 'resume-all',
      icon: '▶',
      title: '继续全部任务',
      meta: '恢复队列中已暂停的任务',
      keys: '继续 恢复 全部 resume start',
      run: h.onResumeAll,
    },
    {
      id: 'cap-500',
      icon: '⚡',
      title: '上传限速：500 KB/s',
      meta: '调整下载引擎全局上传上限',
      keys: '限速 500 500k pcdn 上传 limit',
      run: () => h.onSetUploadCap(500),
    },
    {
      id: 'cap-1024',
      icon: '⚡',
      title: '上传限速：1 MB/s',
      meta: '调整下载引擎全局上传上限（1024 KB/s）',
      keys: '限速 1m 1024 上传 limit',
      run: () => h.onSetUploadCap(1024),
    },
    {
      id: 'cap-2048',
      icon: '⚡',
      title: '上传限速：2 MB/s（默认）',
      meta: '调整下载引擎全局上传上限（2048 KB/s）',
      keys: '限速 2m 2048 上传 limit',
      run: () => h.onSetUploadCap(2048),
    },
    {
      id: 'sleep-all',
      icon: '☾',
      title: '休眠全部引擎',
      meta: '停止 Prowlarr 与下载引擎以释放内存',
      keys: '休眠 sleep 释放 内存 停止',
      run: h.onSleepAll,
    },
    {
      id: 'wake-dl',
      icon: '⚡',
      title: '启动下载引擎',
      meta: '手动唤醒内置 BT 下载引擎',
      keys: '唤醒 wake 启动 引擎 rqbit',
      run: h.onWakeDownloadEngine,
    },
    {
      id: 'go-engines',
      icon: '⚙',
      title: '打开引擎管理',
      meta: '查看引擎状态、网卡绑定与日志',
      keys: '网卡 nic tun 引擎 日志 engines',
      run: h.onGoEngines,
    },
    {
      id: 'open-settings',
      icon: '⌘',
      title: '打开设置',
      meta: '修改媒体库目录、限速与 API Key',
      keys: '设置 settings 目录 磁盘 jellyfin tmdb',
      run: h.onOpenSettings,
    },
  ];
}

export function matchSpotlightCommands(
  rawQuery: string,
  commands: SpotlightCommand[],
): { isExplicit: boolean; matched: SpotlightCommand[] } {
  const isExplicit = rawQuery.startsWith('>') || rawQuery.startsWith('》');
  const clean = rawQuery.replace(/^[>》]\s*/, '').trim().toLowerCase();
  if (isExplicit) {
    if (!clean) return { isExplicit, matched: commands };
    return {
      isExplicit,
      matched: commands.filter((c) => `${c.title} ${c.meta} ${c.keys}`.toLowerCase().includes(clean)),
    };
  }
  if (!clean) return { isExplicit, matched: [] };
  const matched = commands
    .filter(
      (c) =>
        c.keys
          .toLowerCase()
          .split(/\s+/)
          .some((k) => k.length >= 2 && clean.includes(k)) ||
        c.title.toLowerCase().includes(clean),
    )
    .slice(0, 3);
  return { isExplicit, matched };
}
