// Mock watch-history imports: a Netflix file that matches over a few status checks.
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

let running = 0;
let total = 0;
let last: Record<string, unknown> | undefined;
const sources = new Map<string, number>();

export function handleHistoryImport(method: string, path: string, body: unknown): Response | null {
  if (method === 'GET' && path === '/history/imports') {
    if (running > 0 && --running === 0) {
      last = { source: 'netflix', rows: 640, titles: total, matched: total - 9, notFound: 9, inLibrary: 23, markedWatched: 57, at: new Date().toISOString() };
      sources.set('netflix', total - 9);
    }
    return json({
      running: running > 0,
      ...(running > 0 ? { source: 'netflix', done: Math.round(total * (1 - running / 4)), total } : {}),
      ...(last ? { last } : {}),
      sources: [...sources].map(([source, titles]) => ({ source, titles, lastWatched: new Date().toISOString() })),
    });
  }
  if (method === 'POST' && path === '/history/imports') {
    const b = body as { text?: string; profileName?: string };
    if (/^Profile Name,/i.test(b.text ?? '') && !b.profileName) {
      return json({ error: { code: 'choose_profile', message: 'This file has every profile on the Netflix account. Pick which one is yours.', data: { profiles: ['Joe', 'Kids'] } } }, 400);
    }
    running = 4;
    total = 180;
    return json({ started: true, rows: 640, titles: total }, 202);
  }
  const m = /^\/history\/imports\/([^/]+)$/.exec(path);
  if (method === 'DELETE' && m) {
    sources.delete(decodeURIComponent(m[1]));
    return new Response(null, { status: 204 });
  }
  return null;
}
