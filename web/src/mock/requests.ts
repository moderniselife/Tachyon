// Mock requests, including the missing seasons and episodes of shows in the library.
import { allDefs, find, hash, type Def } from './data';
import { MARKETING, artUrls } from './marketing';
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const defaultCatalogue = [
  { mediaType: 'movie', tmdbId: 603, title: 'The Matrix', year: 1999, overview: 'A hacker learns the truth about his world.', poster: null, status: 'available', titleId: null },
  { mediaType: 'movie', tmdbId: 604, title: 'The Matrix Reloaded', year: 2003, overview: 'Neo and the rebels fight on.', poster: null, status: 'none', titleId: null },
  { mediaType: 'tv', tmdbId: 1399, title: 'Game of Thrones', year: 2011, overview: 'Noble families fight for the Iron Throne.', poster: null, status: 'none', titleId: null },
  { mediaType: 'tv', tmdbId: 66732, title: 'Stranger Things', year: 2016, overview: 'A boy vanishes in a small town.', poster: null, status: 'processing', titleId: null },
];
const catalogue: typeof defaultCatalogue = MARKETING ? [] : defaultCatalogue;
let config = {
  enabled: true,
  mode: 'native',
  url: '',
  hasKey: false,
  autoApprove: false,
  autoApproveAdmins: true,
  perAccount: false,
  movieQuota: { limit: 5, days: 7 },
  seriesQuota: { limit: 0, days: 0 },
  indexer: { kind: 'schrodrive', url: 'http://192.168.1.124:8978', hasKey: false },
  client: { kind: 'schrodrive', url: 'http://192.168.1.124:8978', username: '', hasPassword: false, category: '' },
  quality: { resolution: 1080, maxMovieGb: 30, maxEpisodeGb: 6, minSeeders: 3, exclude: [] as string[] },
  trackers: [{ id: 'pt1', name: 'Example Tracker', kind: 'unit3d', url: 'https://tracker.example.org', hasKey: true, enabled: true, always: false, ratio: 1, hours: 72, both: false, keepRatio: 1 }] as unknown[],
};
type Req = Record<string, unknown> & { id: string; status: string; detail: string | null };
const defaultRequests: Req[] = [
  { id: 'r5', user: 'sam', mediaType: 'movie', tmdbId: 604, title: 'The Matrix Reloaded', year: 2003, poster: null, seasons: null, status: 'pending', createdAt: '2026-12-08T09:00:00Z', titleId: null, backend: 'native', detail: null },
  { id: 'r1', user: 'joe', mediaType: 'tv', tmdbId: 66732, title: 'Stranger Things', year: 2016, poster: null, seasons: null, status: 'sent', createdAt: '2026-12-07T09:00:00Z', titleId: null, backend: 'native', detail: 'Sent Stranger.Things.S01.1080p.WEB' },
  { id: 'r0', user: 'mia', mediaType: 'movie', tmdbId: 701, title: 'Twin', year: 2001, poster: null, seasons: null, status: 'failed', createdAt: '2026-12-06T09:00:00Z', titleId: null, backend: 'native', detail: '1 result found, none fit (1 cam, screener or sample)' },
];
// Marketing set: requests with real posters (the films are open movies; statuses show the flow).
const marketingRequests: Req[] = [
  { id: 'r4', user: 'joe', mediaType: 'movie', tmdbId: 910004, title: 'Charge', year: 2022, poster: artUrls('charge').poster, seasons: null, status: 'sent', createdAt: '2026-12-08T09:00:00Z', titleId: null, backend: 'native', detail: 'Sent Charge.2022.1080p.WEB' },
  { id: 'r3', user: 'joe', mediaType: 'movie', tmdbId: 910003, title: 'Cosmos Laundromat', year: 2015, poster: artUrls('cosmos-laundromat').poster, seasons: null, status: 'pending', createdAt: '2026-12-08T07:30:00Z', titleId: null, backend: 'native', detail: null },
  { id: 'r2', user: 'joe', mediaType: 'movie', tmdbId: 910002, title: 'Sprite Fright', year: 2021, poster: artUrls('sprite-fright').poster, seasons: null, status: 'failed', createdAt: '2026-12-06T09:00:00Z', titleId: null, backend: 'native', detail: '1 result found, none fit (1 cam, screener or sample)' },
  { id: 'r1', user: 'joe', mediaType: 'movie', tmdbId: 910001, title: 'Sintel', year: 2010, poster: artUrls('sintel').poster, seasons: null, status: 'available', createdAt: '2026-12-02T09:00:00Z', titleId: 'sintel', backend: 'native', detail: null },
];
let requests: Req[] = MARKETING ? marketingRequests : defaultRequests;
let next = MARKETING ? 5 : 2;

/** A stand-in TMDB id for a library show. */
const tmdbOf = (def: Def) => 100000 + (hash(def.id) % 90000);
const libraryShows = () => allDefs().filter((d) => d.kind === 'show' && !d.absolute && d.seasons.length > 0);

/** What the mock TMDB says: the last season has two more aired episodes than the library, and a new season has aired. */
function missingFor(def: Def) {
  const openReqs = requests.filter((r) => r.tmdbId === tmdbOf(def) && r.mediaType === 'tv' && r.status !== 'declined' && r.status !== 'available');
  const requested = {
    all: openReqs.some((r) => !r.seasons && !r.episodes),
    seasons: openReqs.flatMap((r) => (r.seasons as number[] | null) ?? []),
    episodes: openReqs.flatMap((r) => (r.episodes as Array<{ season: number; episode: number }> | null) ?? []),
  };
  const seasons = def.seasons.map((n, i) => {
    const gaps = i === def.seasons.length - 1 ? [n + 1, n + 2] : [];
    return {
      number: i + 1, name: `Season ${i + 1}`, airDate: `${def.year + i}-01-15`, episodeCount: n + gaps.length, haveCount: n, wholeSeasonMissing: false,
      missing: gaps.map((e) => ({ episode: e, name: `Episode ${e}`, airDate: `${def.year + i + 1}-03-0${e - n}`, still: null })),
    };
  });
  const fresh = def.seasons.length + 1;
  seasons.push({
    number: fresh, name: `Season ${fresh}`, airDate: `${def.year + fresh - 1}-01-15`, episodeCount: 8, haveCount: 0, wholeSeasonMissing: true,
    missing: Array.from({ length: 8 }, (_, i) => ({ episode: i + 1, name: `Episode ${i + 1}`, airDate: `${def.year + fresh - 1}-02-${10 + i}`, still: null })),
  });
  return { tmdbId: tmdbOf(def), seasons, upcoming: { season: fresh + 1, episode: 1, name: 'Premiere', airDate: '2027-03-01' }, requested };
}

export function handleRequests(method: string, path: string, q: URLSearchParams, body: unknown): Response | null {
  if (method === 'GET' && path === '/requests/status') return json({ enabled: config.enabled, canRequest: config.enabled });
  if (method === 'GET' && path === '/requests/search') {
    const s = (q.get('q') ?? '').toLowerCase();
    const inLibrary = (MARKETING ? allDefs() : libraryShows()).map((d) => ({ mediaType: d.kind === 'movie' ? 'movie' : 'tv', tmdbId: tmdbOf(d), title: d.title, year: d.year, overview: d.overview, poster: d.poster ?? null, status: 'available', titleId: d.id }));
    return json({ items: [...catalogue, ...inLibrary].filter((c) => c.title.toLowerCase().includes(s)), page: 1, totalPages: 1 });
  }
  const seasonsOf = /^\/requests\/shows\/(\d+)\/seasons$/.exec(path);
  if (method === 'GET' && seasonsOf) {
    const id = Number(seasonsOf[1]);
    const open = requests.filter((r) => r.tmdbId === id && r.mediaType === 'tv' && r.status !== 'declined' && r.status !== 'available');
    const requested = { all: open.some((r) => !r.seasons && !r.episodes), seasons: open.flatMap((r) => (r.seasons as number[] | null) ?? []), episodes: [] as Array<{ season: number; episode: number }> };
    const seasons = [1, 2, 3].map((n) => ({ number: n, name: `Season ${n}`, airDate: `${2010 + n}-01-15`, episodeCount: 8, haveCount: 0, wholeSeasonMissing: true, missing: Array.from({ length: 8 }, (_, i) => ({ episode: i + 1, name: `Episode ${i + 1}`, airDate: `${2010 + n}-02-1${i}`, still: null })) }));
    return json({ tmdbId: id, seasons, upcoming: null, requested });
  }
  const miss = /^\/titles\/([^/]+)\/missing$/.exec(path);
  if (method === 'GET' && miss) {
    const def = find(miss[1]);
    if (!def || def.kind !== 'show' || def.absolute) return json({ error: { code: 'not_found', message: 'No TMDB match for this show' } }, 404);
    return json(missingFor(def));
  }
  if (method === 'GET' && path === '/requests') return json({ items: requests });
  if (method === 'POST' && path === '/requests') {
    const b = body as { mediaType: string; tmdbId: number; seasons?: number[]; episodes?: Array<{ season: number; episode: number }> };
    const lib = libraryShows().find((d) => tmdbOf(d) === b.tmdbId);
    const c = catalogue.find((x) => x.tmdbId === b.tmdbId) ?? (lib ? { mediaType: 'tv', tmdbId: b.tmdbId, title: lib.title, year: lib.year, status: 'available' } : undefined);
    if (!c) return json({ error: { code: 'not_found', message: 'not found' } }, 404);
    const id = `r${next++}`;
    requests = [{ id, user: 'joe', mediaType: c.mediaType, tmdbId: c.tmdbId, title: c.title, year: c.year, poster: null, seasons: b.seasons ?? null, episodes: b.episodes ?? null, fulfilled: [], status: 'pending', createdAt: new Date().toISOString(), titleId: null, backend: 'native', detail: null }, ...requests];
    if (!lib) c.status = 'pending';
    return json({ id, title: c.title, status: 'pending' });
  }
  const del = /^\/requests\/([^/]+)$/.exec(path);
  if (method === 'DELETE' && del) {
    requests = requests.filter((r) => r.id !== del[1]);
    return new Response(null, { status: 204 });
  }
  if (method === 'GET' && path === '/admin/requests/config') return json(config);
  if (method === 'PUT' && path === '/admin/requests/config') {
    const b = body as Partial<typeof config> & { apiKey?: string; indexer?: { apiKey?: string }; client?: { password?: string } };
    config = {
      ...config,
      ...b,
      hasKey: b.apiKey !== undefined ? b.apiKey !== '' : config.hasKey,
      indexer: { ...config.indexer, ...b.indexer, hasKey: b.indexer?.apiKey !== undefined ? b.indexer.apiKey !== '' : config.indexer.hasKey },
      client: { ...config.client, ...b.client, hasPassword: b.client?.password !== undefined ? b.client.password !== '' : config.client.hasPassword },
    };
    for (const k of ['apiKey'] as const) delete (config as Record<string, unknown>)[k];
    delete (config.indexer as Record<string, unknown>).apiKey;
    delete (config.client as Record<string, unknown>).password;
    return json(config);
  }
  if (method === 'POST' && path === '/admin/requests/test') {
    const t = (body as { target?: string }).target;
    return json(t === 'indexer' ? { ok: true, results: 42 } : t === 'client' ? { ok: true, version: 'SchroDrive answered' } : { ok: true, version: '2.7.0' });
  }
  const act = /^\/admin\/requests\/([^/]+)\/(approve|decline|retry)$/.exec(path);
  if (method === 'POST' && act) {
    const status = act[2] === 'decline' ? 'declined' : 'approved';
    requests = requests.map((r) => (r.id === act[1] ? { ...r, status, detail: null } : r));
    return json({ id: act[1], status });
  }
  return null;
}
