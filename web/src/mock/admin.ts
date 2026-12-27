// Realistic, mutable admin data for `npm run dev:mock`. Mirrors /api/v1/admin/*.
import { adminPage } from './adminPages';
import type {
  About, ActivityStats, CanaryProbe, CanaryProbeSummary, CanaryResponse, CanaryRunInfo, ProbeStatus, AdminLibrary, DuplicateCopy, DuplicateItem, DuplicateReport, AdminSession, AdminSource, AdminUser, Dashboard, HistoryItem, Invite, LibraryInput,
  LogLevel, LogLine, RemoteCheck, RemoteInfo, RemoteNonce, SetupStatus, SettingItem, SettingValue, SourceInput, SyncJob, TaskInfo, TranscodeWorker, UpdateInfo, WorkersResponse,
} from '../admin/types';

const T0 = Date.now();
const ago = (secs: number) => new Date(Date.now() - secs * 1000).toISOString();
const ahead = (secs: number) => new Date(Date.now() + secs * 1000).toISOString();
const GB = 1024 ** 3;
const TB = 1024 ** 4;
const STARTED = T0 - (3 * 86400 + 4 * 3600 + 17 * 60) * 1000;
const wobble = (base: number, amp: number, period = 9000) => base + Math.sin((Date.now() - T0) / period) * amp;

let seq = 0;
const nid = (p: string) => `${p}${++seq + 100}`;

const tv = <T extends number | null>(value: T) => ({ value, default: value, overridden: false });
/** The per-source tuning a source starts with. */
const tuned = (max: number | null, chunk: number | null, rpm: number | null = null, webAdded = false): Pick<AdminSource, 'tuning' | 'webAdded' | 'user' | 'restartPending'> => ({
  tuning: { maxConnections: tv(max ?? 16), requestsPerMinute: tv(rpm), startChunkSeconds: tv(chunk), slowMs: tv(null), linkCacheSecs: tv(null) },
  webAdded,
  user: null,
  restartPending: false,
});

// ---- sources ---------------------------------------------------------------------------------
const sources: AdminSource[] = [
  { id: 's1', name: 'seedbox-a', kind: 'http', health: 'healthy', latencyP50Ms: 38, latencyP95Ms: 91, checkedAt: ago(22), files: 41_320, bytes: 18.4 * TB, baseUrl: 'https://seedbox-a.example.net/dav', root: null, hasAuth: true, maxConnections: 24, startChunkSeconds: 4, connections: { inUse: 3, max: 24 }, ...tuned(24, 4, 120) },
  { id: 's2', name: 'seedbox-b', kind: 'http', health: 'degraded', latencyP50Ms: 412, latencyP95Ms: 1380, checkedAt: ago(41), files: 12_904, bytes: 6.1 * TB, baseUrl: 'https://seedbox-b.example.net/dav', root: null, hasAuth: true, maxConnections: 12, startChunkSeconds: 6, connections: { inUse: 1, max: 12 }, ...tuned(12, 6) },
  { id: 's3', name: 'nas-local', kind: 'local', health: 'healthy', latencyP50Ms: 2, latencyP95Ms: 6, checkedAt: ago(8), files: 3_212, bytes: 2.2 * TB, baseUrl: null, root: '/mnt/nas/media', hasAuth: false, maxConnections: null, startChunkSeconds: null, connections: null, ...tuned(null, null) },
  { id: 's4', name: 'archive-cold', kind: 'http', health: 'down', latencyP50Ms: null, latencyP95Ms: null, checkedAt: ago(55), files: 802, bytes: 0.9 * TB, baseUrl: 'https://archive.example.org/files', root: null, hasAuth: false, maxConnections: 4, startChunkSeconds: null, connections: { inUse: 0, max: 4 }, ...tuned(4, null) },
];
let jobs: SyncJob[] = [
  { id: 1, source: 'seedbox-a', state: 'done', startedAt: ago(5400), finishedAt: ago(5290), scanned: 41_320, stats: { added: 14, updated: 3, removed: 0 }, error: null },
];

// ---- libraries -------------------------------------------------------------------------------
const leftOut = new Set<string>();
const MOCK_GROUPS = [
  { source: 'webdav', pathPrefix: 'kdrama', excludePrefixes: [] as string[], files: 21000, bytes: 121 * TB, guess: 'shows' as const, counts: { episodes: 20800, movies: 120, music: 0, books: 0, courses: 0 } },
  { source: 'webdav', pathPrefix: 'asiandrama', excludePrefixes: ['asiandrama/movies'], files: 5200, bytes: 26 * TB, guess: 'shows' as const, counts: { episodes: 5100, movies: 40, music: 0, books: 0, courses: 0 } },
  { source: 'webdav', pathPrefix: 'asiandrama/movies', excludePrefixes: [] as string[], files: 600, bytes: 4 * TB, guess: 'movies' as const, counts: { episodes: 0, movies: 590, music: 0, books: 0, courses: 0 } },
];
function unassignedGroups() {
  const groups = MOCK_GROUPS.map((g) => ({
    ...g,
    libraries: libraries.filter((l) => l.kind === g.guess).map((l) => ({ id: l.id, name: l.name, kind: l.kind })),
    newLibraryName: g.guess === 'movies' ? 'Movies' : 'Shows',
    leftOut: leftOut.has(`${g.source}/${g.pathPrefix}`),
  }));
  const sum = (list: typeof groups) => ({ files: list.reduce((n, g) => n + g.files, 0), bytes: list.reduce((n, g) => n + g.bytes, 0) });
  const copyGroups = [{ source: 'mounts', pathPrefix: 'webdav', files: 32458, bytes: 50 * TB, via: [SOURCE_NAMES[0] ?? 'webdav'], leftOut: leftOut.has('mounts/webdav#copies') }];
  const copies = { files: 32458, bytes: 50 * TB, leftOut: sum(copyGroups.filter((c) => c.leftOut) as unknown as typeof groups), groups: copyGroups };
  return { groups, copies, moreGroups: 0, totals: { ...sum(groups), needRule: sum(groups.filter((g) => !g.leftOut)), leftOut: sum(groups.filter((g) => g.leftOut)), waitingForRefresh: { files: 0, bytes: 0 } } };
}

let libraries: AdminLibrary[] = [
  { id: '1', name: 'Movies', kind: 'movies', rules: [{ sources: ['seedbox-a'], pathPrefixes: ['/Movies/'], excludePrefixes: ['/Movies/Trailers/'], all: false }], titles: 3_842, files: 4_120, bytes: 9.7 * TB, createdAt: ago(86400 * 40) },
  { id: '2', name: 'Shows', kind: 'shows', rules: [{ sources: ['seedbox-a', 'seedbox-b'], pathPrefixes: ['/TV/'], excludePrefixes: [], all: false }], titles: 1_204, files: 38_410, bytes: 11.2 * TB, createdAt: ago(86400 * 40) },
  { id: '3', name: 'Anime', kind: 'anime', rules: [{ sources: ['seedbox-b'], pathPrefixes: ['/Anime/'], excludePrefixes: [], all: false }], titles: 612, files: 9_870, bytes: 4.3 * TB, createdAt: ago(86400 * 22) },
  { id: '4', name: 'Home videos', kind: 'mixed', rules: [{ sources: ['nas-local'], pathPrefixes: [], excludePrefixes: [], all: true }], titles: 188, files: 3_212, bytes: 2.2 * TB, createdAt: ago(86400 * 9) },
];
const SOURCE_NAMES = sources.map((s) => s.name);

// ---- users -----------------------------------------------------------------------------------
let users: AdminUser[] = [
  { id: 'u1', name: 'joe', admin: true, libraries: null, maxRating: null, createdAt: ago(86400 * 60), lastPlayed: ago(240), profiles: [{ id: 'p1', name: 'Joe' }, { id: 'p2', name: 'Family' }, { id: 'p3', name: 'Kids' }] },
  { id: 'u2', name: 'maya', admin: false, libraries: ['1', '2', '3'], maxRating: null, createdAt: ago(86400 * 33), lastPlayed: ago(3600 * 5), profiles: [{ id: 'p4', name: 'Maya' }] },
  { id: 'u3', name: 'sam', admin: false, libraries: ['1', '2'], maxRating: 'PG-13', createdAt: ago(86400 * 18), lastPlayed: ago(86400 * 2), profiles: [{ id: 'p5', name: 'Sam' }, { id: 'p6', name: 'Sam (kids)' }] },
  { id: 'u4', name: 'grandma', admin: false, libraries: ['4'], maxRating: 'PG', createdAt: ago(86400 * 6), lastPlayed: null, profiles: [{ id: 'p7', name: 'Gran' }] },
];
let invites: Invite[] = [
  { code: 'K7M2QX9TWB4H', note: 'For Priya', libraries: ['1', '2'], maxUses: 1, uses: 0, expiresAt: ahead(86400 * 2), createdAt: ago(3600 * 20), createdBy: 'joe', status: 'active', path: '/invite/K7M2QX9TWB4H', url: null },
  { code: 'Q3HDN8VZ5RAE', note: null, libraries: null, maxUses: 5, uses: 5, expiresAt: ahead(86400), createdAt: ago(86400 * 5), createdBy: 'joe', status: 'used', path: '/invite/Q3HDN8VZ5RAE', url: null },
  { code: 'W9XC4PLE2TGJ', note: 'Book club', libraries: ['1'], maxUses: 3, uses: 1, expiresAt: ago(3600), createdAt: ago(86400 * 9), createdBy: 'joe', status: 'expired', path: '/invite/W9XC4PLE2TGJ', url: null },
];

// ---- transcode workers -----------------------------------------------------------------------
const workers = (): WorkersResponse => {
  const t = (Date.now() - T0) / 1000;
  const list: TranscodeWorker[] = [
    {
      id: 'w1', name: 'gpu-box', hwaccel: 'nvenc', encoders: ['aac', 'ac3', 'h264_nvenc', 'hevc_nvenc', 'libx264', 'libx265'], slots: 4, slotsInUse: 1, online: true,
      lastHeartbeatAgoSecs: Math.round((t % 5) * 10) / 10, connectedSecs: 3 * 86400 + Math.round(t), version: '0.1.0',
      jobs: [{ id: 'j1', session: 'a2', firstSegment: 412, segmentsUploaded: 38 + Math.floor(t / 4) % 20, runningSecs: 300 + Math.round(t) }],
    },
    { id: 'w2', name: 'nas-cpu', hwaccel: 'none', encoders: ['aac', 'ac3', 'libx264', 'libx265'], slots: 2, slotsInUse: 0, online: true, lastHeartbeatAgoSecs: Math.round(((t + 2) % 5) * 10) / 10, connectedSecs: 7200 + Math.round(t), version: '0.1.0', jobs: [] },
    { id: 'w3', name: 'laptop', hwaccel: 'vaapi', encoders: ['aac', 'h264_vaapi', 'libx264'], slots: 1, slotsInUse: 0, online: false, lastHeartbeatAgoSecs: 340, connectedSecs: 86400, version: '0.1.0', jobs: [] },
  ];
  return { enabled: true, workers: list };
};

// ---- sessions and history --------------------------------------------------------------------
const sessionBase: Omit<AdminSession, 'positionMs' | 'lastSeenSecs'>[] = [
  { id: 'a1', user: 'maya', userId: 'u2', profile: 'Maya', title: 'S02E05 · The Long Night', group: 'Harbour Lights', kind: 'episode', titleId: 'show-1', state: 'playing', method: 'direct', durationMs: 3_120_000, bitrateKbps: 14_200, client: 'Tachyon Web on Chrome', ip: '192.168.1.24', startedAt: ago(1500), sourceLabel: 'seedbox-a' },
  { id: 'a2', user: 'joe', userId: 'u1', profile: 'Family', title: 'Arrival of Spring', group: '', kind: 'movie', titleId: 'movie-3', state: 'paused', method: 'transcode', durationMs: 7_080_000, bitrateKbps: 6_000, client: 'Tachyon TV on Android TV', ip: '192.168.1.40', startedAt: ago(3400), sourceLabel: 'seedbox-b' },
  { id: 'a3', user: 'sam', userId: 'u3', profile: 'Sam', title: 'S01E11 · Signal Fire', group: 'Orbital', kind: 'episode', titleId: 'show-2', state: 'playing', method: 'remux', durationMs: 2_700_000, bitrateKbps: 9_800, client: 'Tachyon Web on Safari', ip: '203.0.113.77', startedAt: ago(620), sourceLabel: 'seedbox-a' },
];
const sessionPos = [1_120_000, 2_880_000, 410_000];
const sessions = (): AdminSession[] =>
  sessionBase.map((s, i) => {
    const elapsed = (Date.now() - T0) / 1000;
    return { ...s, positionMs: sessionPos[i] + (s.state === 'playing' ? Math.round(elapsed * 1000) : 0), lastSeenSecs: Math.floor(elapsed % 5) + 1 };
  });

const TITLES: [string, string, string][] = [
  ['S02E05 · The Long Night', 'Harbour Lights', 'episode'], ['Arrival of Spring', '', 'movie'], ['S01E11 · Signal Fire', 'Orbital', 'episode'],
  ['S03E01 · Reunion', 'Harbour Lights', 'episode'], ['Paper Lanterns', '', 'movie'], ['S01E04 · Cold Open', 'Northern Reach', 'episode'],
  ['Midnight Ferry', '', 'movie'], ['S05E09 · Hollow Crown', 'Kingsmoor', 'episode'], ['S01E01 · Pilot', 'Orbital', 'episode'], ['The Quiet Hour', '', 'movie'],
];
const CLIENTS = ['Tachyon Web on Chrome', 'Tachyon TV on Android TV', 'Tachyon Web on Safari', 'Tachyon iOS', 'Tachyon Web on Firefox'];
const history: HistoryItem[] = Array.from({ length: 64 }, (_, i) => {
  const [title, group, kind] = TITLES[i % TITLES.length];
  const u = users[(i * 7) % 3 === 0 ? 0 : 1 + (i % 3)] ?? users[1];
  const started = 600 + i * 5200 + (i % 4) * 700;
  const dur = kind === 'movie' ? 6_900_000 : 2_900_000;
  const pos = Math.round(dur * (0.25 + ((i * 37) % 75) / 100));
  return {
    id: `h${i}`, user: u.name, profile: u.profiles[0].name, title, group, kind, startedAt: ago(started), endedAt: ago(started - pos / 1000), positionMs: pos, durationMs: dur,
    watchedSecs: Math.round(pos / 1000), client: CLIENTS[i % CLIENTS.length], ip: i % 5 === 0 ? '203.0.113.77' : '192.168.1.' + (20 + (i % 30)),
    method: (['direct', 'direct', 'remux', 'transcode'] as const)[i % 4],
  };
});

// ---- settings --------------------------------------------------------------------------------
const settingDefs: SettingItem[] = [
  { key: 'server_name', label: 'Server name', group: 'general', type: 'string', description: 'Shown on the sign-in page and in invites.', value: 'Tachyon', default: 'Tachyon', restart: false, min: null, max: null, options: [] },
  { key: 'invites_enabled', label: 'Allow invites', group: 'general', type: 'bool', description: 'When off, invite links stop working until re-enabled.', value: true, default: true, restart: false, min: null, max: null, options: [] },
  { key: 'index_workers', label: 'Indexer workers', group: 'general', type: 'int', description: 'Parallel probe workers. Takes effect after a restart.', value: 4, default: 4, restart: true, min: 1, max: 64, options: [] },
  { key: 'reconcile_hours', label: 'Re-sync interval (hours)', group: 'general', type: 'int', description: 'How often every source is re-scanned. 0 turns it off.', value: 6, default: 6, restart: true, min: 0, max: 168, options: [] },
  { key: 'transcode_enabled', label: 'Allow transcoding', group: 'playback', type: 'bool', description: 'When off, clients can only direct play or remux.', value: true, default: true, restart: false, min: null, max: null, options: [] },
  { key: 'transcode_max_sessions', label: 'Max simultaneous transcodes', group: 'playback', type: 'int', description: 'Further requests are refused until one finishes.', value: 2, default: 2, restart: false, min: 1, max: 32, options: [] },
  { key: 'transcode_max_bitrate_kbps', label: 'Max transcode bitrate (kbps)', group: 'playback', type: 'int', description: 'Upper bound for transcoded streams.', value: 12000, default: 12000, restart: false, min: 500, max: 100000, options: [] },
  { key: 'download_transcodes', label: 'Download conversions', group: 'playback', type: 'int', description: 'Offline downloads converted at once. They pause while viewers need every transcode slot.', value: 1, default: 1, restart: false, min: 0, max: 16, options: [] },
  { key: 'download_cache_gb', label: 'Download cache (GB)', group: 'playback', type: 'int', description: 'Space for converted offline downloads. Past it, downloads not fetched for 7 days are removed, least recently used first.', value: 50, default: 50, restart: false, min: 1, max: 1000000, options: [] },
  { key: 'transcode_hw_accel', label: 'Hardware acceleration', group: 'playback', type: 'select', description: 'Encoder used for transcoding.', value: 'none', default: 'none', restart: false, min: null, max: null, options: ['none', 'vaapi', 'nvenc', 'qsv'] },
  { key: 'transcode_threads', label: 'Transcode threads', group: 'playback', type: 'int', description: '0 lets ffmpeg decide.', value: 0, default: 0, restart: false, min: 0, max: 64, options: [] },
  { key: 'segment_mb', label: 'Read-ahead segment size (MB)', group: 'streaming', type: 'int', description: 'How much of a file is fetched from a source in one piece while streaming.', value: 8, default: 8, fileValue: 8, saved: false, restart: true, min: 1, max: 512, options: [] },
  { key: 'prefetch_segments', label: 'Segments fetched ahead', group: 'streaming', type: 'int', description: 'How many pieces are fetched ahead of the one being played.', value: 4, default: 4, restart: true, min: 0, max: 64, options: [] },
  { key: 'markers_per_hour', label: 'Intro and credits checks: most per hour', group: 'analysis', type: 'int', description: 'Most episodes and films analysed each hour for skip-intro and credits markers. Leave blank for automatic, which paces itself to what the server and its sources can sustain. 0 = off.', value: null, default: null, nullable: true, restart: true, min: 0, max: 10000, options: [] },
  { key: 'trickplay_per_hour', label: 'Scrub previews: most per hour', group: 'analysis', type: 'int', description: 'Most files started for scrub-preview thumbnails each hour. Leave blank for automatic: the next one starts when the last finishes, unless viewers, the source\'s request budget, bandwidth, the CPU or recent errors say wait. 0 = off.', value: null, default: null, nullable: true, restart: true, min: 0, max: 10000, options: [] },
  { key: 'guide_refresh_hours', label: 'Refresh the guide every (hours)', group: 'livetv', type: 'number', description: 'How often channel lineups and the programme guide are refreshed.', value: 6, default: 6, restart: true, min: 0, max: 168, options: [] },
  { key: 'metadata_language', label: 'Metadata language', group: 'library', type: 'string', description: 'Language for titles and summaries from TMDB.', value: 'en-US', default: 'en-US', restart: true, min: null, max: null, options: [] },
  { key: 'canary_enabled', label: 'Health checks', group: 'health', type: 'bool', description: 'Every few minutes play a movie and an episode, tune each live TV tuner and time the main pages.', value: true, default: true, restart: false, min: null, max: null, options: [] },
  { key: 'canary_interval_minutes', label: 'Health check every (minutes)', group: 'health', type: 'int', description: 'Minutes between health checks.', value: 15, default: 15, restart: false, min: 1, max: 1440, options: [] },
  { key: 'remote_access_enabled', label: 'Remote access', group: 'remote', type: 'bool', description: 'Mark this server as reachable from outside your network.', value: false, default: false, restart: false, min: null, max: null, options: [] },
  { key: 'public_url', label: 'Public URL', group: 'remote', type: 'string', description: 'Used when building invite links.', value: '', default: '', restart: false, min: null, max: null, options: [] },
];

// ---- health canary ---------------------------------------------------------------------------
const CANARY_PROBES: [string, string, number][] = [
  ['movie_start', 'Movie start', 1400], ['movie_seek', 'Movie seek to 40%', 900], ['episode_start', 'Episode start', 1200], ['episode_seek', 'Episode seek to 40%', 800],
  ['direct_pattern', 'Direct play: tail read', 600], ['live_1', 'Live TV: HDHomeRun', 3100], ['search', 'Search', 90], ['home', 'Home page', 140], ['admin', 'Admin dashboard', 60],
];
const grade = (ms: number): ProbeStatus => (ms > 6_000 ? 'slow' : 'ok');
const rnd = (i: number, k: number) => {
  const x = Math.sin(i * 12.9898 + k * 78.233) * 43758.5453;
  return x - Math.floor(x);
};
/** One run per 15 minutes for 7 days; a couple of failures and slow starts to look lived in. */
const canaryRuns: { id: number; at: string; durationMs: number; probes: CanaryProbe[] }[] = Array.from({ length: 7 * 96 }, (_, n) => {
  const i = 7 * 96 - 1 - n;
  const probes: CanaryProbe[] = CANARY_PROBES.map(([id, name, base], k) => {
    const r = rnd(i, k);
    let ms = Math.round(base * (0.6 + r * 0.9));
    if (id === 'movie_start' && i % 211 === 5) ms = 16_400;
    if (id === 'live_1' && i % 130 === 7) return { id, name, status: 'fail', error: 'no segment after 20 s (HTTP 502: tuner did not answer)' } as CanaryProbe;
    if (id === 'episode_start' && i % 97 === 3) ms = 7_300;
    if (id === 'episode_start' && i % 53 === 9) return { id, name, status: 'skipped', detail: 'skipped: provider pushing back (seedbox-b)' } as CanaryProbe;
    const status = grade(ms);
    return { id, name, status, ms, detail: status === 'ok' ? undefined : undefined, error: undefined };
  });
  return { id: 1000 + n, at: ago(i * 900 + 60), durationMs: 9000 + Math.round(rnd(i, 99) * 4000), probes };
});

function canaryResponse(days: number): CanaryResponse {
  const since = Date.now() - days * 86400_000;
  const runs = canaryRuns.filter((r) => new Date(r.at).getTime() >= since);
  const probes: CanaryProbeSummary[] = CANARY_PROBES.map(([id, name]) => {
    const pts = runs.map((r) => ({ at: r.at, p: r.probes.find((x) => x.id === id)! })).filter((x) => x.p && x.p.status !== 'skipped');
    const ms = pts.map((x) => x.p.ms ?? 0).sort((a, b) => a - b);
    const rank = (q: number) => (ms.length ? ms[Math.min(ms.length, Math.max(1, Math.ceil(q * ms.length))) - 1] : null);
    const fails = pts.filter((x) => x.p.status === 'fail');
    const lastFail = fails[fails.length - 1];
    return {
      id, name, runs: pts.length, successRate: pts.length ? (pts.length - fails.length) / pts.length : null, slow: pts.filter((x) => x.p.status === 'slow').length,
      p50Ms: rank(0.5), p95Ms: rank(0.95), lastStatus: runs.length ? runs[runs.length - 1].probes.find((x) => x.id === id)!.status : 'ok',
      lastFailure: lastFail ? { at: lastFail.at, error: lastFail.p.error ?? 'failed', runId: 0 } : null,
      series: pts.slice(-96).map((x) => ({ at: x.at, ms: x.p.ms ?? null, status: x.p.status })),
    };
  });
  const runInfo: CanaryRunInfo[] = runs.map((r) => ({ id: r.id, at: r.at, ok: !r.probes.some((x) => x.status === 'fail'), durationMs: r.durationMs, failed: r.probes.filter((x) => x.status === 'fail').map((x) => x.id) }));
  const last = runs[runs.length - 1];
  return {
    days, enabled: true, intervalMinutes: 15, running: false, slowMs: 6000, runs: runInfo, probes,
    latest: last ? {
      id: last.id, at: last.at, ok: !last.probes.some((x) => x.status === 'fail'), durationMs: last.durationMs, probes: last.probes,
      sources: sources.filter((x) => x.kind === 'http').map((x) => ({ name: x.name, health: x.health, p50Ms: x.latencyP50Ms, p95Ms: x.latencyP95Ms, learnedRequestsPerMinute: x.name === 'seedbox-a' ? 96 : null, requestsLastMinute: x.name === 'seedbox-a' ? 31 : 4, recentlyBusy: x.name === 'seedbox-b', freeConnections: x.connections ? x.connections.max - x.connections.inUse : 0, maxConnections: x.maxConnections ?? 0 })),
      host: { ioPressureAvg60: 1.8, diskFreePercent: 42.5 },
    } : null,
  };
}

// ---- tasks -----------------------------------------------------------------------------------
const tasks: TaskInfo[] = [
  { id: 'reconcile', name: 'Re-sync sources', description: 'Scan every source for new, changed and removed files.', schedule: 'interval', intervalSecs: 21600, lastRun: ago(5400), lastDurationMs: 110_000, lastResult: '14 added, 3 updated, 0 removed', nextRun: ahead(16200), state: 'idle', runnable: true },
  { id: 'index', name: 'Media indexer', description: 'Probes new files for streams, duration and metadata.', schedule: 'continuous', intervalSecs: null, lastRun: ago(40), lastDurationMs: null, lastResult: 'Running: 2,314 queued', nextRun: null, state: 'running', runnable: false },
  { id: 'health', name: 'Source health checks', description: 'Probe every source and record latency.', schedule: 'interval', intervalSecs: 60, lastRun: ago(22), lastDurationMs: 640, lastResult: '3 healthy, 1 down', nextRun: ahead(38), state: 'idle', runnable: true },
  { id: 'assign', name: 'Refresh library assignment', description: 'Re-evaluate library rules for every title.', schedule: 'manual', intervalSecs: null, lastRun: ago(86400 * 2), lastDurationMs: 4_200, lastResult: '0 titles moved', nextRun: null, state: 'idle', runnable: true },
  { id: 'markers', name: 'Intro and credits detection', description: 'Finds the intro and credits of episodes, and where the credits of films start.', schedule: 'continuous', intervalSecs: null, lastRun: ago(90), lastDurationMs: 4_000, lastResult: 'season 12: 8 of 8 episodes got markers', nextRun: null, state: 'idle', runnable: false, pace: { mode: 'automatic', ceilingPerHour: null, state: 'waiting', limit: 'viewers', message: 'Waiting: someone is watching', perHour: 41, backlog: { waiting: 2340, episodes: 2300, films: 40, etaSecs: 2 * 86400, countedAt: ago(300) } }, last24h: { made: 31, stopped: 4 } },
  { id: 'cache', name: 'Clean image cache', description: 'Remove cached artwork that is no longer referenced.', schedule: 'manual', intervalSecs: null, lastRun: null, lastDurationMs: null, lastResult: null, nextRun: null, state: 'idle', runnable: true },
];

// ---- logs ------------------------------------------------------------------------------------
const LOG_MSGS: [LogLevel, string, string][] = [
  ['INFO', 'tachyon_api', 'GET /api/v1/home 200 12ms'], ['INFO', 'tachyon::indexer', 'probed 24 files in 3.1s (7.7/s)'], ['DEBUG', 'tachyon_media::range', 'range 0-1048575 served from seedbox-a (41ms)'],
  ['WARN', 'tachyon::events', 'seedbox-b: probe slow (1.2s), marking degraded'], ['INFO', 'tachyon_api::admin', 'session a1 started: maya on Tachyon Web on Chrome'],
  ['ERROR', 'tachyon::admin_hooks', 'archive-cold: connection refused (os error 111)'], ['INFO', 'tachyon::events', 'reconcile seedbox-a: 41320 files, 14 added'],
  ['DEBUG', 'sqlx::query', 'SELECT id, name FROM libraries ORDER BY id'], ['INFO', 'tachyon_api', 'POST /api/v1/sessions/a3/progress 204 2ms'],
];
const logs: LogLine[] = Array.from({ length: 240 }, (_, i) => {
  const [level, target, message] = LOG_MSGS[(i * 5) % LOG_MSGS.length];
  return { seq: i + 1, time: ago((240 - i) * 3), level, target, message };
});
function pushLog() {
  const [level, target, message] = LOG_MSGS[Math.floor(Math.random() * LOG_MSGS.length)];
  logs.push({ seq: logs.length + 1, time: new Date().toISOString(), level, target, message });
  if (logs.length > 5000) logs.shift();
}

// ---- derived ---------------------------------------------------------------------------------
const totals = () => libraries.reduce((a, l) => ({ titles: a.titles + l.titles, files: a.files + l.files, bytes: a.bytes + l.bytes }), { titles: 0, files: 0, bytes: 0 });

export function dashboard(): Dashboard {
  return {
    server: { name: 'Tachyon', version: '0.9.0', uptimeSecs: Math.floor((Date.now() - STARTED) / 1000), startedAt: new Date(STARTED).toISOString(), listen: '0.0.0.0:8080' },
    system: { cpus: 8, cpuPercent: Math.round(wobble(31, 14)), load: [1.42, 1.18, 0.97], memTotal: 32 * GB, memUsed: wobble(11.6, 0.4) * GB, processRss: 640 * 1024 ** 2, disk: { path: '/var/cache/tachyon', total: 1.8 * TB, free: 1.1 * TB } },
    cache: { entries: 48_212, bytes: 14.6 * GB, dir: '/var/cache/tachyon' },
    libraries: libraries.map((l) => ({ id: l.id, name: l.name, kind: l.kind, titles: l.titles, files: l.files, bytes: l.bytes })),
    unassigned: { titles: 37, files: 52, bytes: 0.04 * TB },
    totals: totals(),
    indexer: { queued: Math.max(0, Math.round(wobble(2314, 300, 20000))), queuedByPriority: { high: 12, normal: 402, low: 1900 }, running: 2, built: 53_870, failed: 41, perMinute: Math.round(wobble(412, 30)) },
    sources,
    nowPlaying: sessions(),
    recentPlays: history.slice(0, 6),
    recentAdditions: [
      { id: 'n1', kind: 'movie', title: 'Midnight Ferry', year: 2025, library: 'Movies', addedAt: ago(1200) },
      { id: 'n2', kind: 'show', title: 'Northern Reach', year: 2024, library: 'Shows', addedAt: ago(5400) },
      { id: 'n3', kind: 'anime', title: 'Glass Orchard', year: 2026, library: 'Anime', addedAt: ago(9000) },
      { id: 'n4', kind: 'movie', title: 'The Quiet Hour', year: 2023, library: 'Movies', addedAt: ago(14000) },
    ],
  };
}

export function stats(days: number): ActivityStats {
  const perDay = Array.from({ length: days }, (_, i) => {
    const d = new Date(Date.now() - (days - 1 - i) * 86400_000);
    const weekend = [0, 6].includes(d.getDay());
    const plays = Math.round(6 + ((i * 7) % 9) + (weekend ? 7 : 0));
    return { day: d.toISOString().slice(0, 10), plays, minutes: plays * 41 };
  });
  const plays = perDay.reduce((a, d) => a + d.plays, 0);
  return {
    days,
    totals: { plays, minutes: perDay.reduce((a, d) => a + d.minutes, 0), users: users.length },
    perDay,
    topTitles: [
      { title: 'Harbour Lights', kind: 'show', plays: Math.round(plays * 0.21), users: 3 }, { title: 'Orbital', kind: 'show', plays: Math.round(plays * 0.15), users: 2 },
      { title: 'Arrival of Spring', kind: 'movie', plays: Math.round(plays * 0.09), users: 3 }, { title: 'Kingsmoor', kind: 'show', plays: Math.round(plays * 0.07), users: 1 },
      { title: 'Paper Lanterns', kind: 'movie', plays: Math.round(plays * 0.05), users: 2 },
    ],
    perUser: [
      { user: 'maya', plays: Math.round(plays * 0.42), minutes: Math.round(plays * 0.42 * 41), lastPlayed: ago(3600 * 5) },
      { user: 'joe', plays: Math.round(plays * 0.38), minutes: Math.round(plays * 0.38 * 41), lastPlayed: ago(240) },
      { user: 'sam', plays: Math.round(plays * 0.2), minutes: Math.round(plays * 0.2 * 41), lastPlayed: ago(86400 * 2) },
    ],
    byClient: [{ client: 'Tachyon Web on Chrome', plays: Math.round(plays * 0.4) }, { client: 'Tachyon TV on Android TV', plays: Math.round(plays * 0.32) }, { client: 'Tachyon Web on Safari', plays: Math.round(plays * 0.18) }, { client: 'Tachyon iOS', plays: Math.round(plays * 0.1) }],
    byMethod: [{ method: 'direct', plays: Math.round(plays * 0.62) }, { method: 'remux', plays: Math.round(plays * 0.24) }, { method: 'transcode', plays: Math.round(plays * 0.14) }],
  };
}

const about = (): About => ({
  name: 'Tachyon', version: '0.9.0', license: 'AGPL-3.0', repository: 'https://github.com/tachyon-media/tachyon', os: 'linux', arch: 'x86_64',
  startedAt: new Date(STARTED).toISOString(), uptimeSecs: Math.floor((Date.now() - STARTED) / 1000), database: 'PostgreSQL 16.3', cacheDir: '/var/cache/tachyon', logBuffer: { lines: logs.length, capacity: 5000 },
});

// ---- router ----------------------------------------------------------------------------------
type Reply = { status: number; body?: unknown };
const ok = (body?: unknown): Reply => ({ status: body === undefined ? 204 : 200, body });
const err = (status: number, code: string, message: string): Reply => ({ status, body: { error: { code, message } } });

const nameOf = (id: string) => libraries.find((l) => l.id === id)?.name ?? id;
const inviteView = (i: Invite): Invite => ({ ...i, status: i.uses >= i.maxUses ? 'used' : new Date(i.expiresAt) < new Date() ? 'expired' : 'active' });
void nameOf;


// ---- first-run setup, remote access, updates (mirrors crates/api/src/ops.rs) --------------------

const addedInWebApp: string[] = [];
let tmdbSaved = false;
const nonces = new Map<string, { host: string; from: string } | null>();

/** What a source test answers: folders under /missing and addresses without "example" are unreachable. */
export function mockProbe(b: SourceInput): { ok: boolean; error: string | null } {
  if (b.kind === 'local') return b.root?.includes('missing') ? { ok: false, error: 'No such file or directory (os error 2)' } : { ok: true, error: null };
  return b.baseUrl?.includes('example') ? { ok: true, error: null } : { ok: false, error: 'dns error: failed to lookup address information' };
}

function sourceProblem(b: SourceInput, needName: boolean): string | null {
  if (needName && !/^[a-z0-9][a-z0-9_-]{0,39}$/.test(b.name ?? '')) return 'name: use lowercase letters, digits, - and _ (40 characters at most, starting with a letter or digit)';
  if (b.kind === 'local' && !(b.root ?? '').startsWith('/')) return 'root: give the absolute path of the folder, for example /mnt/media';
  if (b.kind === 'http' && !/^https?:\/\/\S+$/.test(b.baseUrl ?? '')) return 'baseUrl: must start with http:// or https://';
  if (b.kind !== 'local' && b.kind !== 'http') return 'kind must be local or http';
  return null;
}

const publicUrlNow = () => String(settingDefs.find((s) => s.key === 'public_url')?.value ?? '').replace(/\/+$/, '');

function remoteInfo(): RemoteInfo {
  const pub = publicUrlNow() || null;
  const cap = Number(settingDefs.find((s) => s.key === 'remote_max_bitrate_kbps')?.value ?? 0);
  const warnings: RemoteInfo['warnings'] = [];
  if (!pub) warnings.push({ level: 'info', text: 'No public URL is set. Set public_url (below or in tachyon.toml) once the server is reachable from outside, so invite links and the app use it.' });
  else if (pub.startsWith('http://')) warnings.push({ level: 'warning', text: 'The public URL is plain http. Passwords and tokens cross the internet unencrypted; put it behind HTTPS (see the proxy snippets).' });
  if (pub && cap === 0) warnings.push({ level: 'info', text: 'Remote clients are not limited. Set remote_max_bitrate_kbps to cap what people outside your network can pull.' });
  const host = pub ? pub.replace(/^https?:\/\//, '').split('/')[0] : 'tachyon.example.com';
  return {
    listen: '0.0.0.0:8790',
    lanUrls: ['http://192.168.1.10:8790', 'http://localhost:8790'],
    publicUrl: pub,
    publicUrlSource: pub ? 'setting' : 'none',
    trustedProxies: ['127.0.0.0/8', '::1/128'],
    remoteMaxBitrateKbps: cap,
    you: { ip: '192.168.1.24', lan: true, viaTrustedProxy: false, host: 'localhost:5173' },
    warnings,
    snippets: {
      caddy: `${host} {\n    reverse_proxy 127.0.0.1:8790 {\n        flush_interval -1\n    }\n}\n`,
      nginx: `server {\n    server_name ${host};\n    location / {\n        proxy_pass http://127.0.0.1:8790;\n        proxy_http_version 1.1;\n        proxy_set_header Upgrade $http_upgrade;\n        proxy_set_header Range $http_range;\n        proxy_buffering off;\n    }\n}\n`,
      traefik: `http:\n  routers:\n    tachyon:\n      rule: "Host(\`${host}\`)"\n      service: tachyon\n`,
      tailscale: 'tailscale serve --bg 8790\n',
    },
    healthPath: '/api/v1/health',
  };
}

/** `GET /health?nonce=`: answers like the server does, and notes that the nonce arrived. */
export function mockHealth(nonce: string | null): { ok: true; nonce: string | null } {
  const known = nonce !== null && nonces.has(nonce);
  if (known) nonces.set(nonce, { host: window.location.host, from: '192.168.1.24' });
  return { ok: true, nonce: known ? nonce : null };
}

function setupHandlers(method: string, p: string, b: Record<string, any>): Reply | null { // eslint-disable-line @typescript-eslint/no-explicit-any
  let m: RegExpExecArray | null;
  if (method === 'GET' && p === '/setup') {
    const s: SetupStatus = {
      sources: sources.map((x) => x.name), addedInWebApp: [...addedInWebApp], libraries: libraries.length,
      tmdb: { configured: tmdbSaved, pendingRestart: tmdbSaved }, restartRequired: addedInWebApp.length > 0 || tmdbSaved, canRestart: true,
    };
    return ok(s);
  }
  if (method === 'POST' && p === '/sources/test') {
    const bad = sourceProblem(b as SourceInput, false);
    if (bad) return err(400, 'bad_request', bad);
    const r = mockProbe(b as SourceInput);
    return ok({ ok: r.ok, health: r.ok ? 'healthy' : 'down', status: null, latencyMs: 24, error: r.error, method: b.kind === 'local' ? 'stat' : 'PROPFIND', checkedAt: new Date().toISOString() });
  }
  if (method === 'POST' && p === '/sources') {
    const bad = sourceProblem(b as SourceInput, true);
    if (bad) return err(400, 'bad_request', bad);
    if (sources.some((x) => x.name === b.name)) return err(409, 'conflict', 'a source with that name already exists');
    sources.push({ id: nid('s'), name: b.name, kind: b.kind, health: 'unknown' as AdminSource['health'], latencyP50Ms: null, latencyP95Ms: null, checkedAt: new Date().toISOString(), files: 0, bytes: 0, baseUrl: b.baseUrl ?? null, root: b.root ?? null, hasAuth: !!b.user, maxConnections: null, startChunkSeconds: null, connections: null, ...tuned(null, null, null, true) });
    SOURCE_NAMES.push(b.name);
    addedInWebApp.push(b.name);
    return { status: 201, body: { name: b.name, kind: b.kind, restartRequired: true } };
  }
  if (method === 'DELETE' && (m = /^\/sources\/([^/]+)$/.exec(p))) {
    const name = decodeURIComponent(m[1]);
    const at = addedInWebApp.indexOf(name);
    if (at < 0) return err(404, 'not_found', 'no source with that name was added in the web app (sources from tachyon.toml are edited in the file)');
    addedInWebApp.splice(at, 1);
    sources.splice(sources.findIndex((x) => x.name === name), 1);
    SOURCE_NAMES.splice(SOURCE_NAMES.indexOf(name), 1);
    return ok();
  }
  if (method === 'POST' && p === '/setup/tmdb') {
    const key = String(b.apiKey ?? '').trim();
    if (!key) {
      tmdbSaved = false;
      return ok({ configured: false, restartRequired: true });
    }
    if (/\s/.test(key)) return err(400, 'bad_request', 'that does not look like a TMDB API key');
    if (key.startsWith('0000')) return err(400, 'bad_request', 'TMDB rejected that key');
    tmdbSaved = true;
    return ok({ configured: true, verified: true, restartRequired: true });
  }
  if (method === 'POST' && p === '/restart') return { status: 202 };
  if (method === 'GET' && p === '/remote') return ok(remoteInfo());
  if (method === 'POST' && p === '/remote/nonce') {
    const url = String(b.publicUrl ?? '').trim().replace(/\/+$/, '') || publicUrlNow();
    if (!url) return err(400, 'bad_request', 'set a public URL first');
    const nonce = Array.from({ length: 32 }, () => '0123456789abcdef'[Math.floor(Math.random() * 16)]).join('');
    nonces.set(nonce, null);
    // The mock answers on this origin, whatever the public URL says.
    const n: RemoteNonce = { nonce, url: `/api/v1/health?nonce=${nonce}`, expiresInSecs: 600 };
    return ok(n);
  }
  if (method === 'POST' && p === '/remote/check') {
    const arrival = nonces.get(String(b.nonce)) ?? null;
    const reachable = !!arrival && !!b.ok;
    const r: RemoteCheck = {
      reachable, arrived: !!arrival, arrivedVia: arrival?.host ?? null, arrivedFrom: arrival?.from ?? null,
      message: reachable ? 'Reachable: the public URL answered, and the request arrived at this server.' : 'The public URL did not answer. Check DNS, the router\'s port forward or tunnel, the firewall and the reverse proxy.',
      browserError: b.error ?? null, note: null,
    };
    return ok(r);
  }
  if (method === 'GET' && p === '/update') {
    const u: UpdateInfo = {
      enabled: true, current: about().version, latest: '0.9.0', updateAvailable: true, url: 'https://github.com/moderniselife/Tachyon/releases/tag/v0.9.0',
      notes: '## What\'s new\n- Faster first frame on cold sources\n- **Remote access** page with a reachability test\n- Fixes for HEVC tone mapping\n\nFull Changelog: https://example.test',
      checkedAt: new Date(Date.now() - 3600_000).toISOString(), error: null,
      install: { method: 'docker', command: 'docker compose pull && docker compose up -d', note: 'Run it in the folder with your docker-compose.yml.' },
    };
    return ok(u);
  }
  return null;
}

let storage = {
  dir: '/var/cache/tachyon',
  disk: { total: 914e9, free: 367e9 },
  move: { phase: 'idle', from: '/var/cache/tachyon', to: null as string | null, copiedBytes: 0, totalBytes: 0, files: 0, message: null as string | null },
  previous: null as string | null,
  inContainer: true,
};

export function handleAdmin(method: string, path: string, q: URLSearchParams, body: unknown): Reply | null {
  const b = (body ?? {}) as Record<string, any>; // eslint-disable-line @typescript-eslint/no-explicit-any
  let m: RegExpExecArray | null;
  if (!path.startsWith('/admin')) return null;
  const p = path.slice('/admin'.length);
  const setupReply = setupHandlers(method, p, b);
  if (setupReply) return setupReply;

  if (method === 'GET' && p === '/dashboard') return ok(dashboard());
  if (method === 'GET' && p === '/sessions') return ok({ sessions: sessions() });
  if (method === 'POST' && p === '/sessions/stop-all') {
    const n = sessionBase.length;
    return ok({ stopped: n, streams: sessionBase.map((s) => ({ id: s.id, kind: s.kind, title: s.title, user: s.user })) });
  }
  if (method === 'POST' && (m = /^\/sessions\/([^/]+)\/stop$/.exec(p))) {
    const s = sessionBase.find((x) => x.id === m![1]);
    return s ? ok({ stopped: 1, streams: [{ id: s.id, kind: s.kind, title: s.title, user: s.user }] }) : err(404, 'not_found', 'that stream has already ended');
  }
  if (method === 'GET' && p === '/activity/stops') return ok({ items: [] });
  if (method === 'GET' && p === '/workers') return ok(workers());
  if (method === 'GET' && p === '/activity/stats') return ok(stats(Number(q.get('days')) || 30));
  if (method === 'GET' && p === '/activity/history') {
    const text = (q.get('q') ?? '').toLowerCase();
    const user = q.get('user') ?? '';
    const rows = history.filter((h) => (!user || h.user === user) && (!text || `${h.title} ${h.group}`.toLowerCase().includes(text)));
    const limit = Number(q.get('limit')) || 25;
    const at = Number(q.get('cursor')) || 0;
    return ok({ items: rows.slice(at, at + limit), nextCursor: at + limit < rows.length ? String(at + limit) : null });
  }

  if (method === 'GET' && p === '/libraries/suggestions') {
    const have = libraries.some((l) => l.kind === 'courses');
    return ok({ suggestions: have ? [] : [{ kind: 'courses', name: 'Courses', source: SOURCE_NAMES[0] ?? 'media', pathPrefix: 'misc/edu', files: 3120, bytes: 0.2 * TB, currentLibrary: libraries[0]?.name ?? null, rules: [{ sources: [SOURCE_NAMES[0] ?? 'media'], pathPrefixes: ['misc/edu'], excludePrefixes: [], all: false }] }] });
  }
  if (method === 'GET' && p === '/libraries/unassigned') return ok(unassignedGroups());
  if (method === 'POST' && p === '/libraries/suggestions/add') {
    const b2 = body as { source: string; pathPrefix: string };
    leftOut.add(`${b2.source}/${b2.pathPrefix}`);
    return ok({ reassigned: 1 });
  }
  if (p === '/libraries/left-out') {
    const bb = body as { source: string; pathPrefix: string; copiesOnly?: boolean };
    const key = method === 'POST' ? `${bb.source}/${bb.pathPrefix}${bb.copiesOnly ? '#copies' : ''}` : `${q.get('source')}/${q.get('pathPrefix')}${q.get('copiesOnly') ? '#copies' : ''}`;
    if (method === 'POST') leftOut.add(key);
    else leftOut.delete(key);
    return ok({ ok: true });
  }
  if (method === 'GET' && p === '/libraries') return ok({ libraries, unassigned: { titles: 37, files: 52, bytes: 0.04 * TB }, sources: SOURCE_NAMES });
  if (method === 'POST' && p === '/libraries/refresh') return ok({ reassigned: 0 });
  if (method === 'POST' && p === '/libraries') {
    const input = body as LibraryInput;
    const lib: AdminLibrary = { id: nid(''), name: input.name, kind: input.kind, rules: input.rules, titles: 0, files: 0, bytes: 0, createdAt: new Date().toISOString() };
    libraries = [...libraries, lib];
    return ok(lib);
  }
  if ((m = /^\/libraries\/([^/]+)$/.exec(p))) {
    const id = m[1];
    if (!libraries.some((l) => l.id === id)) return err(404, 'not_found', 'Library not found');
    if (method === 'PUT') {
      const input = body as LibraryInput;
      libraries = libraries.map((l) => (l.id === id ? { ...l, name: input.name, kind: input.kind, rules: input.rules } : l));
      return ok(libraries.find((l) => l.id === id));
    }
    if (method === 'DELETE') {
      libraries = libraries.filter((l) => l.id !== id);
      users = users.map((u) => (u.libraries ? { ...u, libraries: u.libraries.filter((x) => x !== id) } : u));
      return ok();
    }
  }

  if (method === 'GET' && p === '/sources') return ok({ sources, jobs });
  if (method === 'POST' && (m = /^\/sources\/([^/]+)\/test$/.exec(p))) {
    const s = sources.find((x) => x.name === decodeURIComponent(m![1]));
    if (!s) return err(404, 'not_found', 'Source not found');
    const down = s.health === 'down';
    s.checkedAt = new Date().toISOString();
    return ok({ ok: !down, health: s.health, status: down ? null : 207, latencyMs: s.latencyP50Ms ?? 0, error: down ? 'connection refused (os error 111)' : null, method: s.kind === 'local' ? 'read_dir' : 'PROPFIND', checkedAt: s.checkedAt });
  }
  if (method === 'POST' && (p === '/sources/sync' || /^\/sources\/[^/]+\/sync$/.test(p))) {
    const one = /^\/sources\/([^/]+)\/sync$/.exec(p);
    const names = one ? [decodeURIComponent(one[1])] : Array.isArray(b.sources) ? (b.sources as string[]) : SOURCE_NAMES.filter((n) => n !== 'archive-cold');
    const created: SyncJob[] = names.map((source) => ({ id: ++seq + 100, source, state: 'running', startedAt: new Date().toISOString(), finishedAt: null, scanned: 0, stats: null, error: null }));
    jobs = [...created, ...jobs].slice(0, 8);
    created.forEach((job, i) => {
      const total = sources.find((s) => s.name === job.source)?.files ?? 1000;
      let n = 0;
      const t = setInterval(() => {
        n += Math.ceil(total / 12);
        job.scanned = Math.min(n, total);
        if (n >= total) {
          clearInterval(t);
          job.state = 'done';
          job.finishedAt = new Date().toISOString();
          job.stats = { added: 2 + i, updated: 1, removed: 0 };
        }
      }, 500);
    });
    return ok({ jobs: created });
  }

  if (method === 'GET' && p === '/users') return ok({ users });
  if (method === 'POST' && p === '/users') {
    if (users.some((u) => u.name.toLowerCase() === String(b.name).toLowerCase())) return err(409, 'conflict', 'That username is taken');
    const u: AdminUser = { id: nid('u'), name: b.name, admin: !!b.admin, libraries: b.libraries ?? null, maxRating: b.maxRating ?? null, createdAt: new Date().toISOString(), lastPlayed: null, profiles: [{ id: nid('p'), name: b.name }] };
    users = [...users, u];
    return ok(u);
  }
  if ((m = /^\/users\/([^/]+)$/.exec(p))) {
    const u = users.find((x) => x.id === m![1]);
    if (!u) return err(404, 'not_found', 'User not found');
    if (method === 'PATCH') {
      if (b.admin === false && u.admin && users.filter((x) => x.admin).length === 1) return err(409, 'conflict', 'There must be at least one admin');
      Object.assign(u, { ...(b.name !== undefined && { name: b.name }), ...(b.admin !== undefined && { admin: b.admin }), ...('libraries' in b && { libraries: b.libraries }), ...('maxRating' in b && { maxRating: b.maxRating }) });
      return ok(u);
    }
    if (method === 'DELETE') {
      if (u.admin && users.filter((x) => x.admin).length === 1) return err(409, 'conflict', 'You cannot delete the last admin');
      users = users.filter((x) => x.id !== u.id);
      return ok();
    }
  }
  if (method === 'POST' && /^\/users\/[^/]+\/password$/.test(p)) return ok();
  if (method === 'POST' && (m = /^\/users\/([^/]+)\/profiles$/.exec(p))) {
    const u = users.find((x) => x.id === m![1]);
    if (!u) return err(404, 'not_found', 'User not found');
    u.profiles = [...u.profiles, { id: nid('p'), name: b.name }];
    return ok(u);
  }
  if ((m = /^\/profiles\/([^/]+)$/.exec(p))) {
    const owner = users.find((x) => x.profiles.some((pr) => pr.id === m![1]));
    if (!owner) return err(404, 'not_found', 'Profile not found');
    if (method === 'PATCH') owner.profiles = owner.profiles.map((pr) => (pr.id === m![1] ? { ...pr, name: b.name } : pr));
    if (method === 'DELETE') {
      if (owner.profiles.length === 1) return err(409, 'conflict', 'A user needs at least one profile');
      owner.profiles = owner.profiles.filter((pr) => pr.id !== m![1]);
    }
    return ok();
  }

  if (method === 'GET' && p === '/invites') return ok({ invites: invites.map(inviteView) });
  if (method === 'POST' && p === '/invites') {
    const alphabet = 'ABCDEFGHJKMNPQRSTUVWXYZ23456789';
    const code = Array.from({ length: 12 }, () => alphabet[Math.floor(Math.random() * alphabet.length)]).join('');
    const inv: Invite = { code, note: b.note ?? null, libraries: b.libraries ?? null, maxUses: b.maxUses ?? 1, uses: 0, expiresAt: ahead((b.expiresInHours ?? 72) * 3600), createdAt: new Date().toISOString(), createdBy: 'joe', status: 'active', path: `/invite/${code}`, url: null };
    invites = [inv, ...invites];
    return ok(inv);
  }
  if (method === 'DELETE' && (m = /^\/invites\/([^/]+)$/.exec(p))) {
    invites = invites.filter((i) => i.code !== m![1]);
    return ok();
  }

  if (p.startsWith('/storage')) {
    if (method === 'GET' && p === '/storage') return ok(storage);
    if (method === 'POST' && p === '/storage/move') {
      const to = String((body as { to?: string })?.to ?? '').trim();
      if (!to.startsWith('/')) return { status: 400, body: { error: { code: 'bad_request', message: 'Give the full path of the new folder, starting with /.' } } };
      storage = { ...storage, move: { ...storage.move, phase: 'copying', to, copiedBytes: 41e9, totalBytes: 198e9, files: 4100, message: null } };
      return ok(storage.move);
    }
    if (method === 'DELETE' && p === '/storage/move') {
      storage = { ...storage, move: { ...storage.move, phase: 'cancelled', message: 'Stopped. What was copied so far is still in the new folder; the data stays where it was.' } };
      return ok(storage.move);
    }
    if (method === 'DELETE' && p === '/storage/previous') {
      storage = { ...storage, previous: null };
      return ok();
    }
  }
  if (method === 'GET' && p === '/settings') {
    return ok({
      settings: settingDefs,
      config: [
        { key: 'listen', value: '0.0.0.0:8080', note: 'Restart to change' }, { key: 'database_url', value: 'postgres://tachyon:***@db/tachyon', note: 'Secret redacted' },
        { key: 'cache_dir', value: '/var/cache/tachyon', note: '' }, { key: 'sources', value: 4, note: 'Configured in tachyon.toml' },
      ],
      remote: { listen: '0.0.0.0:8080', publicUrl: String(settingDefs.find((s) => s.key === 'public_url')?.value ?? ''), enabled: !!settingDefs.find((s) => s.key === 'remote_access_enabled')?.value },
    });
  }
  if (method === 'PUT' && p === '/settings') {
    const saved: string[] = [];
    const restartRequired: string[] = [];
    for (const [k, v] of Object.entries(b as Record<string, SettingValue>)) {
      const def = settingDefs.find((s) => s.key === k);
      if (!def) return err(400, 'bad_request', `Unknown setting: ${k}`);
      if (def.type === 'int' && !(def.nullable && v === null) && (typeof v !== 'number' || (def.min !== null && v < def.min) || (def.max !== null && v > def.max))) return err(400, 'bad_request', `${def.label} must be between ${def.min} and ${def.max}`);
      if (def.value !== v) {
        def.value = v;
        def.saved = true;
        saved.push(k);
        if (def.restart) restartRequired.push(k);
      }
    }
    return ok({ saved, restartRequired });
  }

  if (method === 'DELETE' && (m = /^\/settings\/([^/]+)$/.exec(p))) {
    const def = settingDefs.find((s) => s.key === m![1]);
    if (!def) return err(404, 'not_found', 'unknown setting');
    def.value = def.default;
    def.saved = false;
    return ok({ reset: def.key, value: def.value, restartRequired: def.restart });
  }
  if (method === 'PUT' && (m = /^\/sources\/([^/]+)\/settings$/.exec(p))) {
    const src = sources.find((x) => x.name === m![1]);
    if (!src) return err(404, 'not_found', 'no such source');
    const restartRequired: string[] = [];
    for (const [k, v] of Object.entries(b as Record<string, number | string | null>)) {
      if (k in src.tuning) {
        const t = src.tuning[k as keyof typeof src.tuning] as { value: number | null; default: number | null; overridden: boolean };
        t.overridden = v !== null;
        t.value = v === null ? t.default : Number(v);
        if (k === 'maxConnections') restartRequired.push(k);
      } else if (k === 'baseUrl' || k === 'user' || k === 'password') {
        if (!src.webAdded) return err(400, 'bad_request', `${k} of a source from tachyon.toml is edited in the file`);
        if (k === 'baseUrl') src.baseUrl = String(v);
        if (k === 'user') src.user = v ? String(v) : null;
        if (k === 'password') src.hasAuth = v !== null;
        restartRequired.push(k);
      } else return err(400, 'bad_request', `${k} is not a setting a source has`);
    }
    return ok({ saved: true, appliedNow: true, restartRequired, canRestart: false });
  }

  if (method === 'GET' && p === '/playback-errors') {
    const days = Math.min(30, Math.max(1, Number(q.get('days')) || 7));
    return ok({
      days,
      totals: { bug: 4, source: 31 },
      groups: [
        { key: 'a', class: 'bug', classLabel: 'Tachyon bug', code: 'channel_unavailable', message: 'ffmpeg exited (exit status: #) before the stream started: Output file does not contain any stream', kinds: ['channel'], count: 4, subjectCount: 2, subjects: [{ kind: 'channel', id: '1', name: 'Sky News Now', count: 3 }, { kind: 'channel', id: '2', name: 'Panico', count: 1 }], clients: ['Tachyon web'], firstAt: ago(600), lastAt: ago(35) },
        { key: 'b', class: 'source', classLabel: 'Source problem', code: 'channel_unavailable', message: 'Error opening input: Server returned # Forbidden', kinds: ['channel'], count: 31, subjectCount: 6, subjects: [{ kind: 'channel', id: '3', name: 'Lucky Dog', count: 9 }, { kind: 'channel', id: '4', name: 'Sports Grid', count: 8 }], clients: ['Tachyon web'], firstAt: ago(3000), lastAt: ago(5) },
      ],
    });
  }
  if (method === 'GET' && p === '/livetv/down-channels') return ok({ downAfter: 3, items: [{ id: '3', name: 'Lucky Dog', number: '22386', tuner: 'Samsung TV Plus', downUntil: ahead(40), failures: 5, timesDown: 2, lastError: 'Error opening input: Server returned 403 Forbidden', lastFailAt: ago(20) }] });
  if (method === 'GET' && p === '/health/canary') return ok(canaryResponse(Math.min(30, Math.max(1, Number(q.get('days')) || 7))));
  if (method === 'POST' && p === '/health/canary/run') {
    const probes: CanaryProbe[] = CANARY_PROBES.map(([id, name, base]) => ({ id, name, status: 'ok', ms: Math.round(base * (0.7 + Math.random() * 0.6)) }));
    canaryRuns.push({ id: 1000 + canaryRuns.length, at: new Date().toISOString(), durationMs: 9500, probes });
    return ok({ id: 1, at: new Date().toISOString(), ok: true, durationMs: 9500, probes });
  }

  if (method === 'GET' && p === '/tasks') return ok({ tasks });
  if (method === 'POST' && (m = /^\/tasks\/([^/]+)\/run$/.exec(p))) {
    const t = tasks.find((x) => x.id === m![1]);
    if (!t) return err(404, 'not_found', 'Task not found');
    t.state = 'running';
    setTimeout(() => Object.assign(t, { state: 'idle', lastRun: new Date().toISOString(), lastDurationMs: 1800, lastResult: 'Completed' }), 2500);
    return ok();
  }

  if (method === 'GET' && p === '/logs') {
    const min = ['TRACE', 'DEBUG', 'INFO', 'WARN', 'ERROR'].indexOf(q.get('level') ?? 'TRACE');
    const text = (q.get('q') ?? q.get('text') ?? '').toLowerCase();
    const after = Number(q.get('after')) || 0;
    const limit = Number(q.get('limit')) || 500;
    const lines = logs.filter((l) => l.seq > after && ['TRACE', 'DEBUG', 'INFO', 'WARN', 'ERROR'].indexOf(l.level) >= min && (!text || `${l.target} ${l.message}`.toLowerCase().includes(text)));
    return ok({ lines: lines.slice(-limit) });
  }
  if (method === 'GET' && p === '/duplicates') return ok(duplicates(Number(q.get('offset')) || 0, Number(q.get('limit')) || 25));
  if (method === 'GET' && p === '/requests/health') return ok({ state: 'partial', message: 'Some indexers are failing. 1337x.to has no address here.', problems: ['1337x.to has no address here.'] });
  if (method === 'GET' && p === '/indexers') return ok(indexers);
  if (method === 'GET' && p === '/indexers/available') return ok({ available: indexers.indexers.map((i) => ({ ...i, id: i.definition, description: `${i.name} is a made-up tracker`, language: 'en-US', note: null })) });
  if (method === 'POST' && p === '/indexers/import') return ok({ added: ['Open Harbour'], needsLogin: ['Quiet Library'], already: [], notAvailable: ['Old Tracker'] });
  if (p.endsWith('/test')) return ok({ results: 50, error: null });
  if (p.startsWith('/indexers')) return ok({ ...indexers.indexers[0], lastResults: 50 });
  if (p === '/torrent-vpn/check') return ok({ hidden: true, inside: { address: '198.51.100.7', dnsSeenAs: ['198.51.100.7'] }, outside: { address: '203.0.113.20' } });
  if (method === 'GET' && p === '/torrent-vpn') return ok({ enabled: true, vpn });
  if (p === '/torrent-vpn') return ok(vpn);
  if (method === 'GET' && p === '/torrents') return ok(torrents);
  if (p.startsWith('/torrents') || p.startsWith('/torrent-')) return ok({ ok: true, removed: true });
  if (method === 'GET' && p === '/about') return ok(about());
  const page = adminPage(method, p, body);
  if (page !== undefined) return ok(page);
  return err(404, 'not_found', `No mock admin route for ${method} ${path}`);
}

const site = { url: 'https://harbour.example/', links: ['https://harbour.example/', 'https://harbour.example.net/'], error: null as string | null, lastOk: Date.now() - 60_000, lastResults: 50, retryAt: null as number | null, enabled: true };
const indexers = {
  configured: true, searched: true, localTorrents: false, prowlarr: true, problems: ['Prowlarr: Indexers unavailable due to failures: Example Bay'],
  indexers: [
    { ...site, id: 'a1', definition: 'openharbour', name: 'Open Harbour', type: 'public', state: 'ok', settings: [{ name: 'sort', type: 'select', label: 'Sort', value: 'time', options: { time: 'Newest', seeders: 'Seeders' }, secret: false }] },
    { ...site, id: 'b2', definition: 'quietlibrary', name: 'Quiet Library', type: 'private', state: 'resting', error: 'Quiet Library said: Wrong password', retryAt: Date.now() + 3_000_000, settings: [{ name: 'username', type: 'text', label: 'Username', value: 'joe', secret: false }, { name: 'password', type: 'password', label: 'Password', value: '••••••••', secret: true }, { name: 'freeleech', type: 'checkbox', label: 'Search freeleech only', value: false, secret: false }] },
  ],
};

const vpn = { state: 'connected', from: 'saved', kind: 'wireguard', server: 'vpn.example.org:51820', dns: ['10.64.0.1'], error: null };

const torrents = {
  configured: true, enabled: true, status: { interface: 'wg0', freeBytes: 4.2e12, downLimitKbps: 0, upLimitKbps: 5000 },
  trackers: [{ host: 'tracker.example.org', name: 'Example Tracker', ratio: 1, minutes: 4320, both: false, keepRatio: 1, overall: 0.82, torrents: 2, owing: 1, recovering: true }],
  torrents: [
    { hash: 'a'.repeat(40), name: 'Night.Harbour.2024.1080p.WEB-DL', state: 'downloading', error: null, private: true, size: 6.1e9, done: 2.4e9, finished: false, ratio: 0, seededSecs: 0, need: { ratio: 1, minutes: 4320, both: false }, needMet: false, leaving: false, downBps: 18.4e6, upBps: 2e5, peers: 14 },
    { hash: 'b'.repeat(40), name: 'The.Long.Orchard.S02.1080p.WEB-DL', state: 'seeding', error: null, private: true, size: 21.5e9, done: 21.5e9, finished: true, ratio: 0.41, seededSecs: 93_600, need: { ratio: 1, minutes: 4320, both: false }, needMet: false, leaving: false, downBps: 0, upBps: 1.2e6, peers: 3 },
    { hash: 'c'.repeat(40), name: 'Open.Archive.Documentary.720p', state: 'done', error: null, private: false, size: 1.4e9, done: 1.4e9, finished: true, ratio: 1.02, seededSecs: 40_000, need: null, needMet: true, leaving: false, downBps: 0, upBps: 0, peers: 0 },
  ],
};

function duplicates(offset: number, limit: number): DuplicateReport {
  const copy = (n: number, label: string, size: number, score: number, redundant: boolean): DuplicateCopy => ({
    fileId: String(n), label, edition: null, source: 'webdl', storage: 'seedbox-a', size, score, resolution: 1080, hdr: null, videoCodec: 'h264', audioChannels: 6, atmos: false, bitrateKbps: 8000,
    preferred: !redundant, path: `movies/Heat (1995)/Heat.1995.${label.replace(/[^A-Za-z0-9]+/g, '.')}.mkv`, redundant, keptBy: redundant ? '1' : null,
  });
  const items: DuplicateItem[] = [
    { titleId: '12', kind: 'movie', title: 'Heat', showTitle: null, code: null, year: 1995, reclaimableBytes: 21 * GB, copies: [copy(1, '4K HDR10 · Remux', 58 * GB, 905, false), copy(2, '1080p · WEB-DL', 6 * GB, 560, true), copy(3, '1080p · Blu-ray', 15 * GB, 540, true)] },
    { titleId: '31', kind: 'episode', title: 'Pilot', showTitle: 'Severance', code: 'S01E01', year: null, reclaimableBytes: 3 * GB, copies: [copy(4, '4K · WEB-DL', 9 * GB, 640, false), copy(5, '720p · WEBRip', 3 * GB, 300, true)] },
  ];
  return { titles: items.length, redundantFiles: 3, reclaimableBytes: items.reduce((a, i) => a + i.reclaimableBytes, 0), offset, limit, items: items.slice(offset, offset + limit) };
}

setInterval(pushLog, 2500);
