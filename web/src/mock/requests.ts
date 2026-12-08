// Mock Seerr-backed requests.
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const catalogue = [
  { mediaType: 'movie', tmdbId: 603, title: 'The Matrix', year: 1999, overview: 'A hacker learns the truth about his world.', poster: null, status: 'available', titleId: null },
  { mediaType: 'movie', tmdbId: 604, title: 'The Matrix Reloaded', year: 2003, overview: 'Neo and the rebels fight on.', poster: null, status: 'none', titleId: null },
  { mediaType: 'tv', tmdbId: 1399, title: 'Game of Thrones', year: 2011, overview: 'Noble families fight for the Iron Throne.', poster: null, status: 'none', titleId: null },
  { mediaType: 'tv', tmdbId: 66732, title: 'Stranger Things', year: 2016, overview: 'A boy vanishes in a small town.', poster: null, status: 'processing', titleId: null },
];
let config = {
  enabled: true,
  mode: 'native',
  url: '',
  hasKey: false,
  autoApprove: false,
  indexer: { kind: 'schrodrive', url: 'http://192.168.1.124:8978', hasKey: false },
  client: { kind: 'schrodrive', url: 'http://192.168.1.124:8978', username: '', hasPassword: false, category: '' },
  quality: { resolution: 1080, maxMovieGb: 30, maxEpisodeGb: 6, exclude: [] as string[] },
};
let requests: Array<Record<string, unknown> & { id: string; status: string; detail: string | null }> = [
  { id: 'r1', user: 'joe', mediaType: 'tv', tmdbId: 66732, title: 'Stranger Things', year: 2016, poster: null, seasons: null, status: 'sent', createdAt: '2026-12-07T09:00:00Z', titleId: null, backend: 'native', detail: 'Sent Stranger.Things.S01.1080p.WEB' },
  { id: 'r0', user: 'mia', mediaType: 'movie', tmdbId: 701, title: 'Twin', year: 2001, poster: null, seasons: null, status: 'failed', createdAt: '2026-12-06T09:00:00Z', titleId: null, backend: 'native', detail: '1 result found, none fit (1 cam, screener or sample)' },
];
let next = 2;

export function handleRequests(method: string, path: string, q: URLSearchParams, body: unknown): Response | null {
  if (method === 'GET' && path === '/requests/status') return json({ enabled: config.enabled, canRequest: config.enabled });
  if (method === 'GET' && path === '/requests/search') {
    const s = (q.get('q') ?? '').toLowerCase();
    return json({ items: catalogue.filter((c) => c.title.toLowerCase().includes(s)), page: 1, totalPages: 1 });
  }
  if (method === 'GET' && path === '/requests') return json({ items: requests });
  if (method === 'POST' && path === '/requests') {
    const b = body as { mediaType: string; tmdbId: number };
    const c = catalogue.find((x) => x.tmdbId === b.tmdbId);
    if (!c) return json({ error: { code: 'not_found', message: 'not found' } }, 404);
    const id = `r${next++}`;
    requests = [{ id, user: 'joe', mediaType: c.mediaType, tmdbId: c.tmdbId, title: c.title, year: c.year, poster: null, seasons: null, status: 'pending', createdAt: new Date().toISOString(), titleId: null, backend: 'native', detail: null }, ...requests];
    c.status = 'pending';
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
