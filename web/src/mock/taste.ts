import * as db from './data';
import type { TitleCard } from '../api/types';

const ok = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const empty = () => new Response(null, { status: 204 });

const GENRES = [
  ['comedy', 'Comedy'], ['drama', 'Drama'], ['crime', 'Crime'], ['scifi', 'Sci-fi'], ['action', 'Action'], ['thriller', 'Thriller'],
  ['animation', 'Animation'], ['mystery', 'Mystery'], ['horror', 'Horror'], ['fantasy', 'Fantasy'], ['romance', 'Romance'], ['family', 'Family'],
] as const;

// `?onboard` in the page address shows the taste onboarding.
const state = {
  onboarded: false,
  skipped: !new URLSearchParams(window.location.search).has('onboard'),
  love: [] as string[],
  avoid: [] as string[],
  titles: [] as string[],
};

function cards(kind?: string): TitleCard[] {
  return db.allDefs().filter((d) => !kind || d.kind === kind).map(db.cardOf);
}

function genres() {
  const all = cards().filter((c) => c.art.backdrop);
  return GENRES.map(([id, name], i) => ({ id, name, art: all[i % Math.max(1, all.length)]?.art.backdrop ?? null }));
}

function taste() {
  return {
    needsOnboarding: !state.onboarded && !state.skipped, onboarded: state.onboarded, skipped: state.skipped,
    genres: { love: state.love, avoid: state.avoid },
    titles: cards().filter((c) => state.titles.includes(c.id)),
  };
}

function discover(pick: number, genre: string | null) {
  const all = cards().filter((c) => !state.titles.includes(c.id));
  const personal = state.love.length > 0 || state.titles.length > 0;
  const seed = cards().find((c) => c.id === state.titles[0]);
  const withArt = all.filter((c) => c.art.backdrop);
  const p = withArt.length ? withArt[pick % withArt.length] : null;
  const rest = all.filter((c) => c.id !== p?.id);
  const why = seed ? `Because you liked ${seed.title}` : null;
  const rows = [
    ...(seed && !genre ? [{ id: `because:${seed.id}`, title: `Because you liked ${seed.title}`, style: 'poster', items: rest.slice(0, 8) }] : []),
    { id: 'hidden', title: 'Hidden in your library', subtitle: 'Well reviewed, never played here', style: 'landscape', items: rest.filter((c) => c.art.backdrop).slice(2, 8).map((c) => ({ ...c, reason: why })) },
    { id: 'more', title: personal ? 'More for you' : 'Something different', style: 'poster', items: rest.slice(4, 16) },
  ];
  return {
    pick: p ? { ...p, reason: why ?? (personal ? 'Picked for you' : 'Picked at random from your library'), overview: 'A pick from the mock library.' } : null,
    genres: genres().filter((g) => !genre || g.id === genre || true),
    rows: rows.filter((r) => r.items.length > 0),
    personalised: personal,
  };
}

function whatToWatch(q: URLSearchParams) {
  const gone = (q.get('exclude') ?? '').split(',');
  const kind = q.get('kind');
  const all = cards(kind ?? undefined).filter((c) => !gone.includes(c.id));
  const picks = all.slice(0, 12).map((c) => ({ ...c, reason: 'Picked for you. A cozy pick, easy to settle into.', detail: c.kind === 'show' ? '8 episodes \u00B7 7 h' : '1 h 24 min', overview: 'A pick from the mock library.' }));
  return { picks, loosened: [], shelves: [{ id: 'gems', title: 'Hidden gems you never opened', subtitle: 'Well reviewed, and nobody here has played them', items: all.slice(12, 20) }].filter((r) => r.items.length >= 3), personalised: true };
}

export function handleTaste(method: string, path: string, q: URLSearchParams, body: unknown): Response | null {
  if (method === 'GET' && path === '/taste') return ok(taste());
  if (method === 'GET' && path === '/taste/genres') return ok(genres());
  if (method === 'GET' && path === '/taste/titles') {
    const text = (q.get('q') ?? '').toLowerCase();
    return ok({ items: cards(q.get('kind') === 'movie' ? 'movie' : 'show').filter((c) => !text || c.title.toLowerCase().includes(text)) });
  }
  if (method === 'PUT' && path === '/taste') {
    const b = (body ?? {}) as { genres?: { love: string[]; avoid: string[] }; titles?: string[]; done?: boolean; skip?: boolean };
    if (b.genres) {
      state.love = b.genres.love;
      state.avoid = b.genres.avoid;
    }
    if (b.titles) state.titles = b.titles;
    if (b.done) state.onboarded = true;
    if (b.skip) state.skipped = true;
    return ok(taste());
  }
  if (method === 'GET' && path === '/discover') return ok(discover(Number(q.get('pick') ?? 0), q.get('genre')));
  if (method === 'GET' && path === '/what-to-watch') return ok(whatToWatch(q));
  if (method === 'POST' && path === '/taste/events') return empty();
  if (method === 'POST' && /^\/titles\/[^/]+\/not-interested$/.test(path)) return empty();
  return null;
}
