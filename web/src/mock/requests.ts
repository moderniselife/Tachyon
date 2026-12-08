// Mock Seerr-backed requests.
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const catalogue = [
  { mediaType: 'movie', tmdbId: 603, title: 'The Matrix', year: 1999, overview: 'A hacker learns the truth about his world.', poster: null, status: 'available', titleId: null },
  { mediaType: 'movie', tmdbId: 604, title: 'The Matrix Reloaded', year: 2003, overview: 'Neo and the rebels fight on.', poster: null, status: 'none', titleId: null },
  { mediaType: 'tv', tmdbId: 1399, title: 'Game of Thrones', year: 2011, overview: 'Noble families fight for the Iron Throne.', poster: null, status: 'none', titleId: null },
  { mediaType: 'tv', tmdbId: 66732, title: 'Stranger Things', year: 2016, overview: 'A boy vanishes in a small town.', poster: null, status: 'processing', titleId: null },
];
let config = { enabled: true, url: 'http://192.168.1.124:5055', hasKey: true };
let requests = [
  { id: 'r1', user: 'joe', mediaType: 'tv', tmdbId: 66732, title: 'Stranger Things', year: 2016, poster: null, seasons: null, status: 'approved', createdAt: '2026-12-07T09:00:00Z', titleId: null },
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
    requests = [{ id, user: 'joe', mediaType: c.mediaType, tmdbId: c.tmdbId, title: c.title, year: c.year, poster: null, seasons: null, status: 'pending', createdAt: new Date().toISOString(), titleId: null }, ...requests];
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
    const b = body as { enabled?: boolean; url?: string; apiKey?: string };
    config = { enabled: b.enabled ?? config.enabled, url: b.url ?? config.url, hasKey: b.apiKey !== undefined ? b.apiKey !== '' : config.hasKey };
    return json(config);
  }
  if (method === 'POST' && path === '/admin/requests/test') return json({ ok: true, version: '2.7.0' });
  return null;
}
