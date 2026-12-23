export type NavView = 'discover' | 'search' | 'downloads' | 'engines';
export type ThemeMode = 'system' | 'dark' | 'light';
export type UploadCap = '500' | '1024' | '2048' | '3072' | '0';
export type DirectCategory = 'all' | 'movie' | 'tv';
export type DrawerTab = 'peers' | 'trackers' | 'files' | 'pieces';

export interface MediaCard {
  id: number;
  kind: 'movie' | 'tv' | 'person' | string;
  title: string;
  originalTitle: string;
  year: string;
  rating: number;
  overview: string;
  posterPath?: string | null;
  backdropPath?: string | null;
  logoPath?: string | null;
  extraBackdrops?: string[];
}

export interface HomeDiscoverPayload {
  configured: boolean;
  hero: MediaCard[];
  featuredLandscape: MediaCard[];
  trending: MediaCard[];
  movies: MediaCard[];
  tv: MediaCard[];
  topRated: MediaCard[];
}

export interface CastMember {
  id: number;
  name: string;
  character?: string;
  profilePath?: string | null;
}

export interface SeasonInfo {
  seasonNumber: number;
  name?: string;
  episodeCount?: number;
}

export interface TitleDetail extends MediaCard {
  runtime?: number | null;
  genres?: string[];
  trailerKey?: string | null;
  director?: CastMember | null;
  cast?: CastMember[];
  seasons?: SeasonInfo[];
}

export interface PersonDetail {
  id: number;
  name: string;
  department?: string;
  biography?: string;
  birthday?: string | null;
  placeOfBirth?: string | null;
  profilePath?: string | null;
  knownFor?: MediaCard[];
}

export interface DiskVolume {
  root: string;
  label: string;
  path: string;
  freeBytes: number;
  totalBytes: number;
  usedPercent: number;
  lowSpace?: boolean;
  criticalSpace?: boolean;
}

export interface DiskSummary {
  movies?: DiskVolume | null;
  tv?: DiskVolume | null;
  volumes?: DiskVolume[];
}

export interface ServiceStatus {
  id: string;
  name: string;
  port: number;
  pid?: number | null;
  webuiUrl: string;
  state?: { kind?: string };
}

export interface StackSnapshot {
  installDir?: string;
  hasTmdbKey: boolean;
  hasJellyfinKey?: boolean;
  prowlarrInstalled?: boolean;
  qbInstalled?: boolean;
  qbIniReady?: boolean;
  qbBoundNic?: string | null;
  downloadEngine?: 'embeddedRqbit' | 'qbittorrent' | string;
  uploadLimitKB?: number;
  uploadLimitKb?: number;
  idleSleepMins: number;
  autostartEnabled?: boolean;
  moviesDir?: string;
  tvDir?: string;
  mediaServerName?: string;
  mediaServerOnline?: boolean;
  mediaServerUrl?: string;
  warnings?: string[];
  disk?: DiskSummary;
  services: ServiceStatus[];
}

export interface ReleaseProbe {
  speedTier?: 'blazing' | 'fast' | 'moderate' | 'slow' | 'dead' | 'unknown' | string;
  speedLabel?: string;
  liveSeeders: number;
  liveLeechers: number;
  liveCompleted: number;
  trackersResponded: number;
  peerProbed?: boolean;
  sampledPeers?: number;
  ipv6Peers?: number;
  cnIpv6Peers?: number;
  cmccIpv6Peers?: number;
}

export interface ReleaseBadges {
  resolution?: string;
  remux?: boolean;
  dolbyVision?: boolean;
  hdr?: boolean;
  truehd?: boolean;
  ddp?: boolean;
  atmos?: boolean;
  pureDts?: boolean;
  russianDubOnly?: boolean;
  multiIndexerCount?: number;
}

export interface ReleaseItem {
  guid: string;
  title: string;
  indexer: string;
  sizeBytes: number;
  seeders: number;
  infoHash?: string;
  magnetUrl?: string;
  downloadUrl?: string;
  hasMagnet?: boolean;
  hasTorrent?: boolean;
  linkType?: string;
  isTv?: boolean;
  badges?: ReleaseBadges;
  probe?: ReleaseProbe | null;
}

export interface HealthCheck {
  title: string;
  detail: string;
  level?: 'ok' | 'warn' | 'error' | string;
  actionLabel?: string;
  actionKind?: 'engines' | 'settings' | 'refresh' | 'wake' | string;
}

export interface HealthReport {
  level?: 'ok' | 'warn' | 'error' | 'idle' | string;
  headline?: string;
  checks?: HealthCheck[];
}

export interface PeerBreakdown {
  live?: number;
  liveTcp?: number;
  liveUtp?: number;
  liveSeeders?: number;
  connecting?: number;
  seen?: number;
  queued?: number;
}

export interface TorrentTask {
  hash: string;
  name: string;
  progress: number;
  sizeBytes: number;
  dlspeedBps: number;
  upspeedBps: number;
  etaSecs: number;
  seeds: number;
  paused: boolean;
  state: string;
  category?: string;
}

export interface DownloadSnapshot {
  online: boolean;
  downBps: number;
  upBps: number;
  activeNic?: string | null;
  encryptionMode?: string;
  dhtNodes?: number;
  trackerCount?: number;
  uploadLimitKB?: number;
  uploadLimitKb?: number;
  peerBreakdown?: PeerBreakdown;
  health?: HealthReport;
  disk?: DiskSummary;
  tasks: TorrentTask[];
}

export interface TorrentDetail {
  peerBreakdown?: PeerBreakdown;
  peers?: Array<{
    addr: string;
    client: string;
    connKind: string;
    state: string;
    incoming?: boolean;
    downloadedBytes: number;
    uploadedBytes: number;
  }>;
  trackers?: string[];
  files?: Array<{
    id: number;
    path: string;
    sizeBytes: number;
    progressBytes: number;
    included: boolean;
  }>;
  piecesHave?: number;
  piecesTotal?: number;
  pieceBuckets?: number[];
}

export interface NetworkAdapter {
  id: string;
  friendlyName: string;
  description: string;
  linkSpeedMbps: number;
  isVirtual: boolean;
  recommended: boolean;
}

export interface NetworkAudit {
  boundInterface?: string | null;
  recommendedInterface?: string | null;
  proxyTunDetected?: boolean;
  adapters?: NetworkAdapter[];
}

export interface BootstrapStatus {
  phase: 'idle' | 'running' | 'done' | 'error' | string;
  percent?: number;
  step?: string;
  message?: string;
  logs?: string[];
}

export interface TabloSample {
  down: number;
  up: number;
  tag: 'idle' | 'normal' | 'surge' | 'warn';
}

export interface TabloEvent {
  kind: 'normal' | 'ok' | 'warn';
  text: string;
  ts: string;
}
