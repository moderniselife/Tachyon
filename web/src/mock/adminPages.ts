// Demo data for the admin pages that aren't about the library itself: copies, languages, charts,
// playlist import, notifications, connections and the sign-in log. Saving merges into it.
import type { CopyJob, CopyOverview } from '../admin/copy';
import type { HidingConfig, HidingTitles, LanguageItem, LanguageList, LanguagesConfig } from '../admin/languages';

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const GB = 1e9;
const LANGS = [{ code: 'en', name: 'English' }, { code: 'de', name: 'German' }, { code: 'fr', name: 'French' }, { code: 'it', name: 'Italian' }, { code: 'ja', name: 'Japanese' }];
const LIBS = [{ id: 'l1', name: 'Movies', kind: 'movie' }, { id: 'l2', name: 'Shows', kind: 'show' }, { id: 'l3', name: 'Anime', kind: 'show' }];

const job = (id: string, label: string, status: CopyJob['status'], progress: number, total: number, more: Partial<CopyJob> = {}): CopyJob => ({
  id, batchId: null, titleId: 't1', label, source: 'seedbox-a', sourcePath: `/Movies/${label}.mkv`, destination: 'nas-local', destPath: `/mnt/nas/media/Movies/${label}.mkv`, status,
  bytesTotal: total, bytesDone: total * progress, progress, attempts: 1, error: null, note: null, createdAt: ago(90), startedAt: status === 'queued' ? null : ago(40), finishedAt: status === 'done' || status === 'failed' ? ago(12) : null, ...more,
});

const copies: CopyOverview = {
  settings: { destination: 'nas-local', moviesFolder: 'Movies', showsFolder: 'TV', libraryFolders: {}, concurrency: 2, sourceConcurrency: {}, bandwidthMbps: null },
  destinationRunning: true,
  localSources: [{ name: 'nas-local', root: '/mnt/nas/media' }],
  libraries: LIBS,
  counts: { running: { jobs: 1, bytes: 62 * GB, bytesDone: 26 * GB }, queued: { jobs: 1, bytes: 8 * GB, bytesDone: 0 }, done: { jobs: 1, bytes: 14 * GB, bytesDone: 14 * GB }, failed: { jobs: 1, bytes: 9 * GB, bytesDone: 2 * GB } },
};
const copyJobs: CopyJob[] = [
  job('c1', 'Harbour Lights (2019)', 'running', 0.42, 62 * GB),
  job('c2', 'Orbital S01E03', 'queued', 0, 8 * GB),
  job('c3', 'Arrival of Spring (2021)', 'done', 1, 14 * GB),
  job('c4', 'Kingsmoor S02E01', 'failed', 0.2, 9 * GB, { error: 'The source closed the connection three times', attempts: 3 }),
];

const item = (id: string, title: string, status: LanguageItem['status'], found: string, more: Partial<LanguageItem> = {}): LanguageItem => ({
  id, titleId: id, title, year: 2019, kind: 'movie', season: null, episodes: [], whole: false, found: LANGS.filter((l) => l.name === found), summary: `${found} audio only`, status, manual: false, detail: null, proposal: [], updatedAt: ago(50), ...more,
});
const langItems: LanguageItem[] = [
  item('la1', 'Harbour Lights', 'review', 'German', { proposal: [{ label: 'Film', title: 'Harbour.Lights.2019.1080p.WEB-DL.DDP5.1.H.264', size: 7.4 * GB, seeders: 41 }] }),
  item('la2', 'Kingsmoor', 'review', 'French', { kind: 'show', season: 2, episodes: [1, 2, 3], proposal: [{ label: 'S02', title: 'Kingsmoor.S02.1080p.WEB-DL.H.264', size: 21.8 * GB, seeders: 18 }] }),
  item('la3', 'Paper Lanterns', 'open', 'Italian', { detail: 'No English copy found yet. Trying again tonight.' }),
];
const languages: LanguageList = { items: langItems, counts: { review: 2, open: 1, sent: 0, ignored: 3, closed: 12 } };
const langConfig: LanguagesConfig = { preferred: ['en'], replace: 'ask', keepOld: false, languages: LANGS };
const hidingCounts: HidingConfig['counts'] = { episodes: 312, films: 41, shows: 6, unknown: 9, exempt: 2, pending: 0, unknownReasons: { noSignal: 5, unlabelledTracks: 2, multiUnproven: 1, dubbedUnnamed: 1, mixedLanguages: 0 }, sources: { audio: 4100, release: 820, tmdb: 310 } };
const hiding: HidingConfig = {
  enabled: true, preferred: ['en'], anime: 'any', animeLanguages: ['en', 'ja'], libraries: { l3: { mode: 'exempt', languages: [] } }, whenReplaced: 'keep', autoRequestEnglish: false, autoRequestsPerHour: 5, autoRequestsLastHour: 0, requestsNative: true, languages: LANGS,
  libraryList: LIBS, counts: hidingCounts,
};
const hidden = (id: string, title: string, found: string, more = {}): HidingTitles['hidden'][number] => ({ id, kind: 'movie', title, year: 2017, tmdbId: 1, found: LANGS.filter((l) => l.name === found), summary: `${found} audio only`, kept: false, exempt: false, hiddenEpisodes: 0, source: 'audio', requested: false, ...more });
const hidingTitles: HidingTitles = {
  hidden: [hidden('h1', 'Nordlicht', 'German'), hidden('h2', 'La Grande Traversée', 'French', { kind: 'show', hiddenEpisodes: 24, requested: true })],
  exempt: [hidden('h3', 'Sakura Station', 'Japanese', { exempt: true })],
  unknown: [{ id: 'h4', kind: 'movie', title: 'Quiet Frontier', year: 1993, reason: 'noSignal' }],
  counts: hidingCounts,
};
const hidingGroups = [{ code: 'de', name: 'German', titles: 28, movies: 26, episodes: 40, requestable: 21, requested: 2, noTmdb: 1 }, { code: 'fr', name: 'French', titles: 19, movies: 15, episodes: 272, requestable: 12, requested: 1, noTmdb: 0 }];

const kinds = [
  { kind: 'media_pending', label: 'Request waiting for approval', audience: 'admin' },
  { kind: 'media_approved', label: 'Request approved', audience: 'requester' },
  { kind: 'media_available', label: 'Request ready to watch', audience: 'requester' },
  { kind: 'media_declined', label: 'Request declined', audience: 'requester' },
  { kind: 'issue_created', label: 'Problem reported', audience: 'admin' },
  { kind: 'health_failed', label: 'Health check failed', audience: 'admin' },
];

const lib = (sectionKey: string, title: string, kind: string, items: number, enabled = true) => ({ sectionKey, title, kind, items, enabled });

/** GET path (under /admin) → its answer. */
const state: Record<string, unknown> = {
  '/copy': copies,
  '/copy/jobs': { jobs: copyJobs },
  '/languages': languages,
  '/languages/config': langConfig,
  '/language-hiding': hiding,
  '/language-hiding/titles': hidingTitles,
  '/language-hiding/by-language': { languages: hidingGroups },
  '/charts': {
    options: { enabled: true, services: ['netflix', 'prime'], custom: [{ name: 'Staff picks', url: 'https://example.com/list' }], onHome: true, regions: ['AU'], autoRequest: false, autoRequestAllCountries: false },
    region: 'AU',
    services: [{ key: 'netflix', name: 'Netflix' }, { key: 'prime', name: 'Prime Video' }, { key: 'disney', name: 'Disney+' }, { key: 'apple', name: 'Apple TV+' }],
    countries: [{ code: 'AU', name: 'Australia' }, { code: 'US', name: 'United States' }, { code: 'GB', name: 'United Kingdom' }],
    charts: [{ id: 'n1', region: 'AU', name: 'Top 10 shows on Netflix', kind: 'show', count: 10, week: '2026-12-14' }, { id: 'p1', region: 'AU', name: 'Top 10 films on Prime Video', kind: 'movie', count: 10, week: null }],
    errors: ['Staff picks: the list has no titles Tachyon can read'],
    updatedAt: ago(200),
    building: false,
  },
  '/playlist-import': { enabled: true, dailyLimit: 3, maxTracks: 200, syncHours: 24 },
  '/notifications/config': {
    appUrl: 'https://tachyon.example.com',
    smtp: { enabled: true, host: 'smtp.example.com', port: 587, user: 'tachyon', hasPassword: true, from: 'tachyon@example.com', security: 'starttls' },
    discord: { enabled: true, hasUrl: true, username: 'Tachyon', types: ['media_pending', 'health_failed'] },
    webhook: { enabled: false, url: '', hasAuthHeader: false, template: '', types: [] },
    kinds,
  },
  '/plex': {
    linked: true, username: 'demo', options: { friendTitles: 'separate', maxStreams: 2, transcode: 'auto' },
    servers: [
      { machineId: 'm1', name: 'Attic', owner: 'maya', owned: false, enabled: true, online: true, latencyMs: 48, error: null, itemsImported: 3120, importError: null, importing: false, activeStreams: 1, libraries: [lib('1', 'Films', 'movie', 1800), lib('2', 'TV', 'show', 1320)] },
      { machineId: 'm2', name: 'Basement', owner: 'sam', owned: false, enabled: true, online: false, latencyMs: null, error: 'timed out', itemsImported: 410, importError: null, importing: false, activeStreams: 0, libraries: [lib('1', 'Documentaries', 'movie', 410, false)] },
    ],
    activity: [{ machineId: 'm1', server: 'Attic', seconds: 14_400 }],
  },
  '/plex-history': {
    import: { path: '/data/plex/com.plexapp.plugins.library.db', running: false, result: { accounts: 3, plays: 8412, skipped: 12 }, finishedAt: ago(3000) },
    accounts: [
      { id: 1, name: 'maya', watched: 1204, inProgress: 8, profile: { id: 2, name: 'Maya', user: 'maya', linkedToPlex: true }, appliedAt: ago(2900), applied: { watched: 1180, inProgress: 7, notInLibrary: 25 } },
      { id: 2, name: 'Living room', watched: 640, inProgress: 3, profile: null },
    ],
    profiles: [{ id: 1, name: 'Joe', user: 'joe' }, { id: 2, name: 'Maya', user: 'maya', plexUsername: 'maya' }],
  },
  '/youtube': {
    options: { enabled: true, allowRestricted: false, allowWithoutAccount: true, maxHeight: 1080, markWatchedServer: false },
    serverAccount: { checkedAt: ago(30), error: null, linkedAt: ago(9000) }, profilesSignedIn: 2,
    ytdlp: { ready: true, version: '2026.12.10', jsRuntime: 'deno', path: '/usr/local/bin/yt-dlp', error: null }, sessions: [],
  },
  '/automation/tokens': { tokens: [{ id: 'k1', name: 'Home Assistant', hint: 'demo', createdAt: ago(40_000), lastUsedAt: ago(4) }, { id: 'k2', name: 'Lights script', hint: 'mock', createdAt: ago(9000), lastUsedAt: null }] },
  '/security-log': {
    items: [
      { at: ago(5), userId: 'u1', username: 'joe', event: 'sign_in', ip: '192.168.1.24', client: 'Tachyon Web', detail: null },
      { at: ago(300), userId: 'u2', username: 'maya', event: 'password_changed', ip: '192.168.1.40', client: 'Tachyon iOS', detail: null },
      { at: ago(900), userId: null, username: 'admin', event: 'sign_in_failed', ip: '203.0.113.77', client: null, detail: 'no such account' },
    ],
  },
};

const plain = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);

/** The answer for a page above; undefined when the path isn't one of them. */
export function adminPage(method: string, p: string, body: unknown): unknown {
  if (method === 'GET') return state[p];
  const at = p === '/copy/settings' ? '/copy' : p;
  const cur = state[at];
  if (method !== 'PUT' || !plain(cur) || !plain(body)) return undefined;
  const inner = at === '/copy' ? 'settings' : 'options';
  state[at] = plain(cur[inner]) ? { ...cur, [inner]: { ...cur[inner], ...body } } : { ...cur, ...body };
  return state[at];
}
