import type { MediaCard, StackSnapshot } from './types';

export function tmdbProxyImg(path: string | null | undefined, size = 'w780'): string | null {
  if (!path) return null;
  const clean = path.replace(/^\/+/, '');
  if (!clean) return null;
  return `/api/tmdb/img/${size}/${clean}`;
}

export function pickBackdropPath(card: MediaCard | null | undefined, artSeed = 0): string {
  if (!card) return '';
  const pool: string[] = [];
  if (card.backdropPath) pool.push(card.backdropPath);
  if (Array.isArray(card.extraBackdrops)) {
    for (const p of card.extraBackdrops) {
      if (p && !pool.includes(p)) pool.push(p);
    }
  }
  if (!pool.length) return '';
  const idx = (artSeed + ((card.id || 0) % 7)) % pool.length;
  return pool[idx];
}

export function isProwlarrRunning(status: StackSnapshot | null): boolean {
  const svc = (status?.services || []).find((s) => s.id === 'prowlarr');
  return svc?.state?.kind === 'running';
}

export async function apiJson<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, {
    headers: { 'Content-Type': 'application/json', ...(init?.headers || {}) },
    ...init,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error((data as { error?: string }).error || `HTTP ${res.status}`);
  }
  return data as T;
}
