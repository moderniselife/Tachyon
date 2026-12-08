// Mock Trakt: admin config plus one linked-or-not profile.
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

let config = { enabled: true, clientId: 'demo-client-id', hasSecret: true };
let linked = false;
let polls = 0;
let scrobble = true;
let syncWatchlist = false;
let syncing = 0;
let last: { at: string; result: Record<string, number> } | null = null;

const status = () => ({
  configured: config.enabled && !!config.clientId && config.hasSecret,
  linked,
  ...(linked
    ? { username: 'joe', scrobble, syncWatchlist, syncing: syncing > 0, lastSyncAt: last?.at ?? null, lastSync: last?.result ?? null, error: null }
    : {}),
});

export function handleTrakt(method: string, path: string, _q: URLSearchParams, body: unknown): Response | null {
  if (method === 'GET' && path === '/trakt/status') {
    if (syncing > 0 && --syncing === 0) {
      last = { at: new Date().toISOString(), result: { importedMovies: 4, importedEpisodes: 31, exportedMovies: 1, exportedEpisodes: 0, watchlistAdded: syncWatchlist ? 5 : 0, notInLibrary: 12, skipped: 0 } };
    }
    return json(status());
  }
  if (method === 'POST' && path === '/trakt/link/start') {
    polls = 0;
    return json({ userCode: 'A1B2C3D4', verificationUrl: 'https://trakt.tv/activate', expiresIn: 600, interval: 1 });
  }
  if (method === 'POST' && path === '/trakt/link/poll') {
    if (++polls < 3) return json({ status: 'pending' });
    linked = true;
    return json({ status: 'linked' });
  }
  if (method === 'DELETE' && path === '/trakt/link') {
    linked = false;
    last = null;
    return new Response(null, { status: 204 });
  }
  if (method === 'PUT' && path === '/trakt/prefs') {
    const b = body as { scrobble?: boolean; syncWatchlist?: boolean };
    scrobble = b.scrobble ?? scrobble;
    syncWatchlist = b.syncWatchlist ?? syncWatchlist;
    return json(status());
  }
  if (method === 'POST' && path === '/trakt/sync') {
    syncing = 2;
    return json({ started: true }, 202);
  }
  if (method === 'GET' && path === '/admin/trakt/config') return json(config);
  if (method === 'PUT' && path === '/admin/trakt/config') {
    const b = body as { enabled?: boolean; clientId?: string; clientSecret?: string };
    config = { enabled: b.enabled ?? config.enabled, clientId: b.clientId ?? config.clientId, hasSecret: b.clientSecret !== undefined ? b.clientSecret !== '' : config.hasSecret };
    return json(config);
  }
  if (method === 'POST' && path === '/admin/trakt/test') return json({ ok: true });
  return null;
}
