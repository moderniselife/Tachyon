// Types mirror the admin section of docs/api.md (/api/v1/admin/*).

export type Method = 'direct' | 'remux' | 'transcode';
export type Health = 'unknown' | 'healthy' | 'degraded' | 'down';

export interface AdminSession {
  id: string;
  user: string;
  userId: string;
  profile: string;
  title: string;
  group: string;
  /** `live` is a Live TV channel and `youtube` a YouTube video: no title page, no position. */
  kind: 'movie' | 'episode' | 'live' | 'youtube';
  titleId: string;
  state: 'playing' | 'paused';
  method: Method;
  positionMs: number;
  durationMs: number | null;
  bitrateKbps: number | null;
  client: string;
  ip: string | null;
  startedAt: string;
  lastSeenSecs: number;
  sourceLabel: string;
}

/** A stream an admin stopped, from the activity log. */
export interface StreamStop {
  id: string;
  stoppedAt: string;
  /** Who stopped it. */
  admin: string;
  kind: AdminSession['kind'];
  title: string;
  /** Whose stream it was. */
  user: string;
  profile: string;
  client: string;
  /** What the viewer was told; empty means the standard wording. */
  message: string;
  /** Stopped by "Stop all streams". */
  all: boolean;
}

export interface StopResult {
  stopped: number;
  streams: { id: string; kind: AdminSession['kind']; title: string; user: string }[];
}

export interface SystemInfo {
  cpus: number;
  cpuPercent: number | null;
  load: [number, number, number] | null;
  memTotal: number | null;
  memUsed: number | null;
  processRss: number | null;
  disk: { path: string; total: number; free: number } | null;
}

export interface IndexerStats {
  queued: number;
  queuedByPriority: Record<string, number>;
  running: number;
  built: number;
  failed: number;
  perMinute: number;
  /** Jobs waiting for a source that is down (not failed), and those sources. */
  waiting?: number;
  sourcesDown?: string[];
}

export interface SourceConnections {
  inUse: number;
  max: number;
}

export interface AdminSource {
  id: string;
  name: string;
  kind: 'http' | 'local';
  health: Health;
  latencyP50Ms: number | null;
  latencyP95Ms: number | null;
  checkedAt: string;
  files: number;
  bytes: number;
  baseUrl: string | null;
  root: string | null;
  hasAuth: boolean;
  maxConnections: number | null;
  startChunkSeconds: number | null;
  /** The request budget learned from the provider pushing back (429s), when it has. */
  learnedRequestsPerMinute?: number | null;
  connections: SourceConnections | null;
  tuning: SourceTuning;
  /** Added in the web app, so its address and sign-in can be edited here. */
  webAdded: boolean;
  /** The sign-in name of a web source; the password is never sent. */
  user: string | null;
  /** A saved connection limit differs from the one running. */
  restartPending: boolean;
}

/** One per-source number: what applies now, the config file's value, and whether it was changed in the panel. */
export interface TuningValue<T = number | null> {
  value: T;
  default: T;
  overridden: boolean;
}

export interface SourceTuning {
  maxConnections: TuningValue<number>;
  requestsPerMinute: TuningValue;
  startChunkSeconds: TuningValue;
  slowMs: TuningValue;
  linkCacheSecs: TuningValue;
}

export interface DashLibrary {
  id: string;
  name: string;
  kind: string;
  titles: number;
  files: number;
  bytes: number;
}

export interface HistoryItem {
  id: string;
  user: string;
  profile: string;
  title: string;
  group: string;
  kind: string;
  startedAt: string;
  endedAt: string | null;
  positionMs: number;
  durationMs: number | null;
  watchedSecs: number | null;
  client: string;
  ip: string | null;
  method: Method;
}

export interface Addition {
  id: string;
  kind: string;
  title: string;
  year: number | null;
  library: string | null;
  addedAt: string;
}

export interface Dashboard {
  server: { name: string; version: string; uptimeSecs: number; startedAt: string; listen: string | null };
  system: SystemInfo;
  cache: { entries: number; bytes: number; dir: string | null };
  libraries: DashLibrary[];
  unassigned: { titles: number; files: number; bytes: number };
  totals: { titles: number; files: number; bytes: number };
  indexer: IndexerStats | null;
  sources: AdminSource[];
  nowPlaying: AdminSession[];
  recentPlays: HistoryItem[];
  recentAdditions: Addition[];
}

export interface ActivityStats {
  days: number;
  totals: { plays: number; minutes: number; users: number };
  perDay: { day: string; plays: number; minutes: number }[];
  topTitles: { title: string; kind: string; plays: number; users: number }[];
  perUser: { user: string; plays: number; minutes: number; lastPlayed: string | null }[];
  byClient: { client: string; plays: number }[];
  byMethod: { method: Method; plays: number }[];
}

export interface LibraryRule {
  sources: string[];
  pathPrefixes: string[];
  excludePrefixes: string[];
  all: boolean;
}

export type LibraryKind = 'movies' | 'shows' | 'anime' | 'mixed' | 'music' | 'photos' | 'books' | 'courses';

export interface AdminLibrary {
  id: string;
  name: string;
  kind: LibraryKind;
  rules: LibraryRule[];
  titles: number;
  files: number;
  bytes: number;
  createdAt: string;
}

export interface LibrariesResponse {
  libraries: AdminLibrary[];
  unassigned: { titles: number; files: number; bytes: number } | null;
  sources: string[];
}

/** A folder of files that no library takes, with a guess of what it holds (GET /admin/libraries/unassigned). */
export interface UnassignedGroup {
  source: string;
  pathPrefix: string;
  excludePrefixes: string[];
  files: number;
  bytes: number;
  guess: 'movies' | 'shows' | 'music' | 'books' | 'courses' | null;
  counts: { episodes: number; movies: number; music: number; books: number; courses: number };
  /** Libraries of a fitting kind, best first. */
  libraries: { id: string; name: string; kind: string }[];
  /** The name for a new library when none fits. */
  newLibraryName: string | null;
  leftOut: boolean;
}

/** Files under a folder that a library already holds through another source. */
export interface CopyGroup {
  source: string;
  pathPrefix: string;
  files: number;
  bytes: number;
  /** The sources the library's copies are in. */
  via: string[];
  leftOut: boolean;
}

export interface UnassignedResponse {
  groups: UnassignedGroup[];
  copies: { files: number; bytes: number; leftOut: { files: number; bytes: number }; groups: CopyGroup[] };
  moreGroups: number;
  totals: {
    files: number;
    bytes: number;
    needRule: { files: number; bytes: number };
    leftOut: { files: number; bytes: number };
    waitingForRefresh: { files: number; bytes: number };
  };
}

export interface LibraryInput {
  name: string;
  kind: AdminLibrary['kind'];
  rules: LibraryRule[];
}

export interface SyncJob {
  id: number;
  source: string;
  state: 'queued' | 'running' | 'done' | 'failed';
  startedAt: string | null;
  finishedAt: string | null;
  scanned: number;
  stats: Record<string, number> | null;
  error: string | null;
}

export interface ProbeResult {
  ok: boolean;
  health: Health;
  status: number | null;
  latencyMs: number;
  error: string | null;
  method: string;
  checkedAt: string;
}

export interface AdminProfile {
  id: string;
  name: string;
}

export interface AdminUser {
  id: string;
  name: string;
  admin: boolean;
  /** The look-only diagnostics account (for a support bot): reads logs and health, changes nothing. */
  diagnostics?: boolean;
  /** null = every library */
  libraries: string[] | null;
  maxRating: string | null;
  /** What they may do with requests and issues (see Users → Manage). */
  requests?: import('./RequestPerms').UserRequestPerms;
  createdAt: string;
  lastPlayed: string | null;
  /** Songs a day this person's playlist imports may request; null: the server's default. */
  playlistImportLimit?: number | null;
  profiles: AdminProfile[];
}

export interface Invite {
  code: string;
  note: string | null;
  libraries: string[] | null;
  maxUses: number;
  uses: number;
  expiresAt: string;
  createdAt: string;
  createdBy: string | null;
  status: 'active' | 'used' | 'expired';
  path: string;
  url: string | null;
  /** The link that opens the app (null until a public URL is set). */
  joinLink?: string | null;
  publicUrlSet?: boolean;
}

export interface NewUserInput {
  name: string;
  /** Left out when an email is given: the person then signs in by email only. */
  password?: string;
  email?: string;
  admin: boolean;
  libraries: string[] | null;
  maxRating?: string | null;
}

export interface NewInviteInput {
  expiresInHours: number;
  maxUses: number;
  libraries: string[] | null;
  note?: string;
}

export type SettingValue = string | number | boolean | string[] | null;

export interface SettingItem {
  key: string;
  label: string;
  group: 'general' | 'playback' | 'remote' | 'streaming' | 'analysis' | 'livetv' | 'library' | 'health' | 'keys' | 'backups' | 'configbackup';
  /** Where it sits on the Server settings page. */
  section?: ServerSection;
  type: 'string' | 'bool' | 'int' | 'number' | 'select' | 'secret' | 'list';
  /** What a number is counted in ("MB", "seconds", ...). */
  unit?: string;
  /** Its key in tachyon.toml, when the file has one (settings saved here are written there too). */
  fileKey?: string | null;
  /** Saved here, but the running server still uses the old value. */
  restartPending?: boolean;
  description: string;
  value: SettingValue;
  default: SettingValue;
  /** What the config file says, when it says something. */
  fileValue?: SettingValue | null;
  /** Changed in the admin panel (so there is something to reset). */
  saved?: boolean;
  restart: boolean;
  min: number | null;
  max: number | null;
  options: string[];
  /** A whole number that may be left blank (null), which means automatic. */
  nullable?: boolean;
  /** Secrets only: whether a key is in use (saved here or in the config file). The key itself never comes back. */
  isSet?: boolean;
  /** Secrets only: the saved key's last characters, to tell keys apart. */
  hint?: string | null;
}

export interface ConfigEntry {
  key: string;
  value: unknown;
  note: string;
}

export type ServerSection = 'playback' | 'sources' | 'jobs' | 'livetv' | 'email' | 'security' | 'library' | 'general' | 'configbackup';

export interface SettingsResponse {
  settings: SettingItem[];
  config: ConfigEntry[];
  remote: { listen: string | null; publicUrl: string; enabled: boolean };
  /** Keys saved here that the running server has not picked up yet. */
  restartPending?: string[];
  canRestart?: boolean;
  configFile?: { name: string; writable: boolean; note: string | null; backupFolder: string | null } | null;
  startupKeys?: string[];
}

/** What saving says: what applies when, and whether tachyon.toml was written. */
export interface SaveResult {
  saved: string[];
  restartRequired: string[];
  unchecked?: string[];
  canRestart?: boolean;
  file?: { written: boolean; backup: string | null; error: string | null };
}

export interface SettingChange {
  id: number;
  at: string;
  by: string;
  key: string;
  label: string;
  secret: boolean;
  old: SettingValue;
  new: SettingValue;
  action: 'change' | 'reset' | 'undo' | 'restore';
  canUndo: boolean;
}

export interface ConfigBackup {
  name: string;
  at: string;
  bytes: number;
}

/** A transcode job a worker is running. */
export interface WorkerJob {
  id: string;
  session: string;
  firstSegment: number;
  segmentsUploaded: number;
  runningSecs: number;
}

/** A remote transcode worker (`tachyon worker`) as `GET /admin/workers` lists it. */
export interface TranscodeWorker {
  id: string;
  name: string;
  hwaccel: 'none' | 'vaapi' | 'qsv' | 'nvenc';
  encoders: string[];
  slots: number;
  slotsInUse: number;
  online: boolean;
  lastHeartbeatAgoSecs: number;
  connectedSecs: number;
  version: string | null;
  jobs: WorkerJob[];
}

export interface WorkersResponse {
  /** False when `worker_key` is not set in the server config. */
  enabled: boolean;
  workers: TranscodeWorker[];
}

export interface TaskInfo {
  id: string;
  name: string;
  description: string;
  schedule: 'interval' | 'continuous' | 'manual';
  intervalSecs: number | null;
  lastRun: string | null;
  lastDurationMs: number | null;
  lastResult: string | null;
  nextRun: string | null;
  state: 'idle' | 'running' | 'disabled';
  runnable: boolean;
  /** Background analysis jobs: how fast they go and what holds them back. */
  pace?: TaskPace;
  /** Background analysis jobs: what they finished and had cut short in the last 24 hours. */
  last24h?: TaskLast24h;
}

export interface TaskLast24h {
  /** Items finished (sets of preview thumbnails for trickplay). */
  made: number;
  /** Times a running job was stopped to give way (counted since the server started). */
  stopped: number;
}

export interface TaskPace {
  mode: 'automatic' | 'ceiling' | 'off';
  ceilingPerHour: number | null;
  state: 'running' | 'waiting' | 'idle' | 'off';
  /** What holds the job back: viewers, errors, requests, cpu, slow_reads, bandwidth, ceiling. */
  limit: string | null;
  /** The same in plain words, for example "Waiting: someone is watching". */
  message: string;
  /** Jobs started per hour at the current pace. */
  perHour: number | null;
  /** What is waiting, once counted (the server counts when the panel is looked at). */
  backlog?: TaskBacklog;
}

export interface TaskBacklog {
  waiting: number;
  /** Intro and credits only: how many of the waiting are episodes and films. */
  episodes: number | null;
  films: number | null;
  /** Seconds to get through them at the current pace; null when nothing is getting done. */
  etaSecs: number | null;
  countedAt: string | null;
}

export type LogLevel = 'TRACE' | 'DEBUG' | 'INFO' | 'WARN' | 'ERROR';

export interface LogLine {
  seq: number;
  time: string;
  level: LogLevel;
  target: string;
  message: string;
}

export interface About {
  name: string;
  version: string;
  license: string;
  repository: string;
  os: string;
  arch: string;
  startedAt: string;
  uptimeSecs: number;
  database: string;
  cacheDir: string | null;
  logBuffer: { lines: number; capacity: number };
}

// ---- collections and badges ----

export interface CollectionRules {
  library?: number | null;
  kind?: 'movie' | 'show' | null;
  genres?: string[];
  yearMin?: number | null;
  yearMax?: number | null;
  ratingMin?: number | null;
  ratingMax?: number | null;
  addedWithinDays?: number | null;
  networks?: string[];
  keywords?: string[];
  status?: string[];
  watched?: 'watched' | 'unwatched' | 'in-progress' | null;
  titleRegex?: string | null;
  tmdbCollection?: string | null;
  sort?: string | null;
  limit?: number | null;
}

export interface AdminCollection {
  id: string;
  name: string;
  description: string | null;
  kind: 'smart' | 'manual' | 'tmdb';
  rules: CollectionRules;
  pinned: boolean;
  homePosition: number;
  count: number;
  titleIds: string[];
}

export interface CollectionInput {
  name: string;
  description?: string | null;
  kind: 'smart' | 'manual' | 'tmdb';
  rules?: CollectionRules;
  pinned: boolean;
  titleIds?: string[];
}

export interface BadgeRule {
  badge: 'new-episode' | 'new-series' | 'binge-ready' | 'returning' | 'ended';
  enabled: boolean;
  withinDays?: number | null;
  minGapDays?: number | null;
  statuses?: string[];
}

export interface BadgeConfig {
  rules: BadgeRule[];
  tags: { resolution: boolean; hdr: boolean; audio: boolean; minHeight4k: number };
}

// ---- duplicate report ----

import type { Version } from '../api/types';

export interface DuplicateCopy extends Version {
  path: string;
  /** Same edition and the same or worse in every dimension than `keptBy`. */
  redundant: boolean;
  keptBy: string | null;
}

export interface DuplicateItem {
  titleId: string;
  kind: 'movie' | 'episode';
  title: string;
  showTitle: string | null;
  code: string | null;
  year: number | null;
  reclaimableBytes: number;
  copies: DuplicateCopy[];
}

export interface DuplicateReport {
  titles: number;
  redundantFiles: number;
  reclaimableBytes: number;
  offset: number;
  limit: number;
  items: DuplicateItem[];
}

// ---- first-run setup, remote access, updates ----

/** The body of POST /admin/sources and /admin/sources/test. */
export interface SourceInput {
  name: string;
  kind: 'local' | 'http';
  root?: string;
  baseUrl?: string;
  user?: string;
  password?: string;
  maxConnections?: number;
}

export interface SetupStatus {
  sources: string[];
  addedInWebApp: string[];
  libraries: number;
  tmdb: { configured: boolean; pendingRestart: boolean };
  restartRequired: boolean;
  canRestart: boolean;
}

export interface RemoteWarning {
  level: 'info' | 'warning';
  text: string;
}

export interface RemoteInfo {
  listen: string;
  lanUrls: string[];
  publicUrl: string | null;
  publicUrlSource: 'setting' | 'config' | 'none';
  trustedProxies: string[];
  remoteMaxBitrateKbps: number;
  you: { ip: string | null; lan: boolean; viaTrustedProxy: boolean; host: string };
  warnings: RemoteWarning[];
  snippets: { caddy: string; nginx: string; traefik: string; tailscale: string };
  healthPath: string;
}

export interface RemoteNonce {
  nonce: string;
  /** The address the browser fetches: `<public URL>/api/v1/health?nonce=...` */
  url: string;
  expiresInSecs: number;
}

export interface RemoteCheck {
  reachable: boolean;
  arrived: boolean;
  arrivedVia: string | null;
  arrivedFrom: string | null;
  message: string;
  browserError: string | null;
  note: string | null;
}

export interface UpdateInfo {
  enabled: boolean;
  current: string;
  latest: string | null;
  updateAvailable: boolean;
  url: string | null;
  notes: string | null;
  checkedAt: string | null;
  error: string | null;
  install: { method: 'docker' | 'script' | 'unknown'; command: string; alternative?: string; note: string };
}

// ---- health canary ----

export type ProbeStatus = 'ok' | 'slow' | 'fail' | 'skipped';

export interface CanaryProbe {
  id: string;
  name: string;
  status: ProbeStatus;
  ms?: number;
  detail?: string;
  error?: string;
}

export interface CanarySeriesPoint {
  at: string;
  ms: number | null;
  status: ProbeStatus;
}

export interface CanaryProbeSummary {
  id: string;
  name: string;
  /** Runs that did not skip this probe. */
  runs: number;
  /** 0..1; null when it never ran. */
  successRate: number | null;
  slow: number;
  p50Ms: number | null;
  p95Ms: number | null;
  lastStatus: ProbeStatus;
  lastFailure: { at: string; error: string; runId: number } | null;
  series: CanarySeriesPoint[];
}

export interface CanaryRunInfo {
  id: number;
  at: string;
  ok: boolean;
  durationMs: number;
  /** Ids of the probes that failed in this run. */
  failed: string[];
}

export interface CanarySourceStat {
  name: string;
  health: Health;
  p50Ms: number | null;
  p95Ms: number | null;
  learnedRequestsPerMinute: number | null;
  requestsLastMinute: number;
  recentlyBusy: boolean;
  freeConnections: number;
  maxConnections: number;
}

/** One group on the Playback errors page: the same error across titles and channels. */
export interface PlaybackErrorGroup {
  key: string;
  class: 'bug' | 'source';
  classLabel: 'Tachyon bug' | 'Source problem';
  code: string;
  message: string;
  kinds: string[];
  count: number;
  subjectCount: number;
  subjects: { kind: string; id: string | null; name: string; count: number }[];
  clients: string[];
  firstAt: string;
  lastAt: string;
}
export interface PlaybackErrorsResponse {
  days: number;
  groups: PlaybackErrorGroup[];
  totals: { bug: number; source: number };
}
/** A live channel marked down because its source keeps failing. */
export interface DownChannel {
  id: string;
  name: string;
  number: string;
  tuner: string;
  downUntil: string;
  failures: number;
  timesDown: number;
  lastError: string | null;
  lastFailAt: string | null;
}

export interface CanaryLatest {
  id: number;
  at: string;
  ok: boolean;
  durationMs: number;
  probes: CanaryProbe[];
  sources: CanarySourceStat[];
  host: { ioPressureAvg60: number | null; diskFreePercent: number | null; dataDir?: string } | null;
}

export interface CanaryResponse {
  days: number;
  enabled: boolean;
  intervalMinutes: number;
  running: boolean;
  slowMs: number;
  runs: CanaryRunInfo[];
  probes: CanaryProbeSummary[];
  latest: CanaryLatest | null;
}
