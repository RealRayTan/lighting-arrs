import type { DiskSummary, DiskVolume, ReleaseItem, ReleaseProbe } from './types';

export function releaseProbeHash(r: ReleaseItem | null | undefined): string {
  const h = (r?.infoHash || '').trim().toLowerCase();
  return /^[0-9a-f]{40}$/.test(h) ? h : '';
}

export function releaseProbeFor(
  r: ReleaseItem,
  probeCache: ReadonlyMap<string, ReleaseProbe>,
): ReleaseProbe | null {
  const h = releaseProbeHash(r);
  return (h && probeCache.get(h)) || r.probe || null;
}

export function releaseHasMagnet(r: ReleaseItem): boolean {
  return Boolean(r.hasMagnet || r.linkType === 'magnet' || r.magnetUrl);
}

export function releaseHasTorrent(r: ReleaseItem): boolean {
  return Boolean(r.hasTorrent || r.downloadUrl);
}

export function releasePlan2Key(
  r: ReleaseItem,
  prioritizeDomesticSpeed: boolean,
  probeCache: ReadonlyMap<string, ReleaseProbe>,
): number[] {
  const b = r.badges || {};
  const p = releaseProbeFor(r, probeCache);
  const isDead = p?.speedTier === 'dead' || (!p && (r.seeders || 0) === 0);
  const aliveTier = isDead ? 0 : b.russianDubOnly ? 1 : 2;
  const resRank =
    b.resolution === '4K' ? 3 : b.resolution === '1080P' ? 2 : b.resolution === '720P' ? 1 : 0;
  const cmcc = p?.cmccIpv6Peers || 0;
  const cn = p?.cnIpv6Peers || 0;
  const live = p && p.trackersResponded > 0 ? p.liveSeeders || 0 : r.seeders || 0;
  const cnSpeedTier = !prioritizeDomesticSpeed
    ? 0
    : cmcc >= 1
      ? 4
      : cn >= 1
        ? 3
        : p && p.liveSeeders >= 150
          ? 2
          : (p && p.liveSeeders >= 40) || (!p && (r.seeders || 0) >= 80)
            ? 1
            : 0;
  const cnPeerCount = prioritizeDomesticSpeed ? cmcc * 10 + cn : 0;
  const lower = (r.title || '').toLowerCase();
  const remuxRank = b.remux
    ? 2
    : lower.includes('uhd') ||
        lower.includes('bluray') ||
        lower.includes('blu-ray') ||
        (r.sizeBytes || 0) >= 15e9
      ? 1
      : 0;
  const hdrRank = b.dolbyVision ? 2 : b.hdr ? 1 : 0;
  const audioRank = b.truehd ? 3 : b.ddp || b.atmos ? 2 : b.pureDts ? 0 : 1;
  return [
    aliveTier,
    resRank,
    cnSpeedTier,
    cnPeerCount,
    remuxRank,
    hdrRank,
    audioRank,
    live,
    b.multiIndexerCount || 0,
    r.sizeBytes || 0,
  ];
}

export function sortReleasesPlan2(
  items: ReleaseItem[],
  prioritizeDomesticSpeed: boolean,
  probeCache: ReadonlyMap<string, ReleaseProbe>,
): ReleaseItem[] {
  return items.slice().sort((a, b) => {
    const ka = releasePlan2Key(a, prioritizeDomesticSpeed, probeCache);
    const kb = releasePlan2Key(b, prioritizeDomesticSpeed, probeCache);
    for (let i = 0; i < ka.length; i += 1) {
      if (kb[i] !== ka[i]) return kb[i] - ka[i];
    }
    return 0;
  });
}

export function summarizeEmbeddedProbes(
  items: ReleaseItem[],
  probeCache: Map<string, ReleaseProbe>,
  elapsedMs: number,
): string {
  let aliveCount = 0;
  let probedCount = 0;
  let cnHits = 0;
  for (const r of items) {
    const h = releaseProbeHash(r);
    if (h && r.probe) probeCache.set(h, r.probe);
    const p = (h && probeCache.get(h)) || r.probe;
    if (p && p.trackersResponded > 0) {
      probedCount += 1;
      if ((p.liveSeeders || 0) > 0) aliveCount += 1;
      if ((p.cnIpv6Peers || 0) > 0) cnHits += 1;
    }
  }
  const secStr = elapsedMs < 120 ? '缓存秒出' : `${(elapsedMs / 1000).toFixed(1)}s`;
  if (probedCount > 0) {
    return cnHits > 0
      ? `已验活 ${aliveCount}/${probedCount} · 含 ${cnHits} 项国内IPv6 (${secStr})`
      : `已验活 ${aliveCount}/${probedCount} (${secStr})`;
  }
  return secStr;
}

export function getTargetDiskInfo(disk: DiskSummary | null | undefined, cat: string): DiskVolume | null {
  if (!disk) return null;
  return cat === 'tv' ? disk.tv || disk.movies || null : disk.movies || disk.tv || null;
}

export function isDiskTightForRelease(
  sizeBytes: number,
  cat: string,
  disk: DiskSummary | null | undefined,
): boolean {
  if (!sizeBytes || sizeBytes <= 0) return false;
  const vol = getTargetDiskInfo(disk, cat);
  if (!vol || !vol.totalBytes) return false;
  const bufferBytes = 5 * 1024 * 1024 * 1024;
  return sizeBytes + bufferBytes > vol.freeBytes;
}
