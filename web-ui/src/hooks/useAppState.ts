import { useCallback, useEffect, useRef, useState } from 'react';
import { apiJson } from '@/lib/api';
import { fmtSpeed } from '@/lib/format';
import type { DownloadSnapshot, StackSnapshot, TabloEvent, TabloSample } from '@/lib/types';

export function useStatus() {
  const [status, setStatus] = useState<StackSnapshot | null>(null);
  const [online, setOnline] = useState<boolean | null>(null);

  const refreshStatus = useCallback(async () => {
    try {
      const snap = await apiJson<StackSnapshot>('/api/status');
      setStatus(snap);
      setOnline(true);
      return snap;
    } catch {
      setOnline(false);
      return null;
    }
  }, []);

  useEffect(() => {
    refreshStatus();
    const timer = window.setInterval(() => {
      if (!document.hidden) refreshStatus();
    }, 10000);
    return () => window.clearInterval(timer);
  }, [refreshStatus]);

  return { status, setStatus, online, refreshStatus };
}

export function useDownloads(active: boolean) {
  const [snapshot, setSnapshot] = useState<DownloadSnapshot | null>(null);
  const [history, setHistory] = useState<TabloSample[]>([]);
  const [events, setEvents] = useState<TabloEvent[]>([]);
  const [peakBps, setPeakBps] = useState(0);

  const peakRef = useRef(0);
  const prevOnlineRef = useRef<boolean | null>(null);
  const prevCompletedRef = useRef<Set<string>>(new Set());
  const historyLenRef = useRef(0);

  const pushEvent = useCallback((kind: TabloEvent['kind'], text: string) => {
    const now = new Date();
    const ts = `${String(now.getMinutes()).padStart(2, '0')}:${String(now.getSeconds()).padStart(2, '0')}`;
    setEvents((prev) => {
      if (prev.length > 0 && prev[prev.length - 1].text === text) return prev;
      return [...prev.slice(-2), { kind, text, ts }];
    });
  }, []);

  const refreshDownloads = useCallback(async () => {
    try {
      const snap = await apiJson<DownloadSnapshot>('/api/qb/snapshot');
      setSnapshot(snap);

      const down = Number(snap.downBps || 0);
      const up = Number(snap.upBps || 0);
      let tag: TabloSample['tag'] = 'normal';

      if (prevOnlineRef.current === false && snap.online) {
        pushEvent('ok', '▲ 引擎已唤醒');
        tag = 'surge';
      } else if (prevOnlineRef.current === true && !snap.online) {
        pushEvent('normal', '☾ 引擎休眠');
      }
      prevOnlineRef.current = snap.online;

      if (down > peakRef.current && down >= 512 * 1024) {
        const jumped = peakRef.current === 0 || down > peakRef.current * 1.35;
        peakRef.current = down;
        setPeakBps(down);
        if (jumped) {
          tag = 'surge';
          pushEvent('ok', `▲ 提速峰值 ${fmtSpeed(down)}`);
        }
      }

      for (const t of snap.tasks || []) {
        if (
          (t.state === 'completed' || t.state === 'pausedUP' || t.progress >= 0.9999) &&
          !prevCompletedRef.current.has(t.hash)
        ) {
          prevCompletedRef.current.add(t.hash);
          if (historyLenRef.current > 0) {
            pushEvent('ok', '✓ 已停种入库');
          }
        }
      }

      const activeDl = (snap.tasks || []).some((t) => !t.paused && t.progress < 0.9999);
      if (snap.online && activeDl && down === 0 && (snap.peerBreakdown?.live || 0) === 0) {
        tag = 'warn';
        pushEvent('warn', '! 等待高速节点');
      }

      setHistory((prev) => {
        const next = [...prev.slice(-35), { down, up, tag }];
        historyLenRef.current = next.length;
        return next;
      });
      return snap;
    } catch {
      return null;
    }
  }, [pushEvent]);

  useEffect(() => {
    refreshDownloads();
  }, [refreshDownloads]);

  useEffect(() => {
    if (!active) return;
    refreshDownloads();
    const timer = window.setInterval(() => {
      if (!document.hidden) refreshDownloads();
    }, 2200);
    return () => window.clearInterval(timer);
  }, [active, refreshDownloads]);

  return { snapshot, history, events, peakBps, refreshDownloads };
}

export function useLogStream(serviceId: string, active: boolean) {
  const [lines, setLines] = useState<string[]>([]);
  const [live, setLive] = useState(false);

  const loadSnapshot = useCallback(async (svc: string) => {
    try {
      const data = await apiJson<Array<{ stream: string; line: string }>>(`/api/logs/${svc}`);
      setLines((data || []).map((l) => `[${l.stream}] ${l.line}`));
    } catch (e) {
      setLines([`日志加载失败: ${(e as Error).message}`]);
    }
  }, []);

  useEffect(() => {
    if (!active) return;
    setLines([]);
    if (typeof EventSource === 'undefined') {
      setLive(false);
      loadSnapshot(serviceId);
      return;
    }
    setLive(true);
    const es = new EventSource(`/api/logs/${serviceId}/stream`);
    es.onmessage = (ev) => {
      try {
        const line = JSON.parse(ev.data) as { stream: string; line: string };
        setLines((prev) => [...prev.slice(-249), `[${line.stream}] ${line.line}`]);
      } catch {
        // ignore parse errors
      }
    };
    es.onerror = () => {
      es.close();
      setLive(false);
      loadSnapshot(serviceId);
    };
    return () => {
      es.close();
    };
  }, [active, serviceId, loadSnapshot]);

  const clear = useCallback(async () => {
    await apiJson(`/api/logs/${serviceId}/clear`, { method: 'POST' });
    setLines([]);
  }, [serviceId]);

  return { lines, live, refresh: () => loadSnapshot(serviceId), clear };
}
