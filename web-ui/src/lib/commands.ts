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
      meta: '查看实时速率脉冲、节点详情与磁盘余量',
      keys: '下载 队列 downloads queue 速度 进度',
      run: h.onGoDownloads,
    },
    {
      id: 'pause-all',
      icon: '⏸',
      title: '暂停全部下载任务',
      meta: '立即暂停队列中所有活动种子',
      keys: '暂停 全部 pause stop',
      run: h.onPauseAll,
    },
    {
      id: 'resume-all',
      icon: '▶',
      title: '继续全部下载任务',
      meta: '恢复队列中已暂停的下载任务',
      keys: '继续 恢复 全部 resume start',
      run: h.onResumeAll,
    },
    {
      id: 'cap-500',
      icon: '⚡',
      title: '切换上传限速：500 KB/s（严防 PCDN）',
      meta: '即时热更新内置 BT 引擎上行上限',
      keys: '限速 500 500k pcdn 上传 limit',
      run: () => h.onSetUploadCap(500),
    },
    {
      id: 'cap-1024',
      icon: '⚡',
      title: '切换上传限速：1 MB/s（1024 KB/s）',
      meta: '平衡下载握手速率与防 PCDN 保护',
      keys: '限速 1m 1024 上传 limit',
      run: () => h.onSetUploadCap(1024),
    },
    {
      id: 'cap-2048',
      icon: '⚡',
      title: '切换上传限速：2 MB/s（2048 KB/s 推荐默认）',
      meta: '适合高活跃热门 4K 原盘加速抢种',
      keys: '限速 2m 2048 上传 limit',
      run: () => h.onSetUploadCap(2048),
    },
    {
      id: 'sleep-all',
      icon: '☾',
      title: '全部引擎优雅休眠（0 MB 待机）',
      meta: '休眠 Prowlarr 与 BT 引擎释放全部内存',
      keys: '休眠 sleep 释放 内存 停止',
      run: h.onSleepAll,
    },
    {
      id: 'wake-dl',
      icon: '⚡',
      title: '唤醒内置 BT 下载引擎',
      meta: '冷启物理网卡直连与 MSE/PE 加密会话',
      keys: '唤醒 wake 启动 引擎 rqbit',
      run: h.onWakeDownloadEngine,
    },
    {
      id: 'go-engines',
      icon: '⚙',
      title: '引擎状态与物理网卡绑定',
      meta: '查看 TUN 泄漏防护、网卡绑定与实时日志',
      keys: '网卡 nic tun 引擎 日志 engines',
      run: h.onGoEngines,
    },
    {
      id: 'open-settings',
      icon: '⌘',
      title: '打开控制台与影库目录设置',
      meta: '查看磁盘余量、修改电影/剧集入库路径与 Jellyfin Key',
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
