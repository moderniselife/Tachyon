// Mock of the metadata editing routes (`npm run dev:mock`): edit, locks, fix match, artwork,
// split, merge and the "needs a match" list. State lives in memory.
import { allDefs, find, type Def } from './data';
import type { EditField, EditView, ImageChoices, MatchCandidate, ReviewItem } from '../admin/edit';

type Reply = { status: number; body?: unknown };
const ok = (body?: unknown): Reply => ({ status: body === undefined ? 204 : 200, body });
const err = (status: number, code: string, message: string, data?: unknown): Reply => ({ status, body: { error: { code, message, data } } });

const FIELDS: EditField[] = ['title', 'sortTitle', 'originalTitle', 'year', 'overview', 'tagline', 'genres', 'contentRating', 'studios', 'poster', 'backdrop', 'logo', 'tmdbId', 'imdbId', 'tvdbId'];

/** A flat coloured picture standing in for a poster or backdrop. */
function swatch(seed: string, w: number, h: number): string {
  let n = 7;
  for (const c of seed) n = (n * 31 + c.charCodeAt(0)) >>> 0;
  const hue = n % 360;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue},55%,38%)"/><stop offset="1" stop-color="hsl(${(hue + 50) % 360},60%,18%)"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

interface Extra {
  view: EditView;
  reviewed: boolean;
}
const states = new Map<string, Extra>();
let removed = new Set<string>();
let splits = 0;

function build(def: Def): Extra {
  const idx = allDefs().indexOf(def);
  // A few titles start out needing a match, to show the review tab.
  const unsure = idx >= 0 && idx % 37 === 3;
  const none = idx >= 0 && idx % 53 === 5;
  const view: EditView = {
    id: def.id,
    kind: def.kind,
    title: def.title,
    sortTitle: def.title.toLowerCase().replace(/^the /, ''),
    originalTitle: null,
    year: def.year,
    overview: def.overview,
    tagline: null,
    genres: def.genres,
    contentRating: null,
    studios: [],
    poster: null,
    backdrop: null,
    logo: null,
    tmdbId: none ? null : 1000 + idx,
    imdbId: none ? null : `tt${String(2000000 + idx * 17).padStart(7, '0')}`,
    tvdbId: null,
    lockedFields: [],
    match: { matched: !none, source: none ? null : 'auto', confidence: none ? null : unsure ? 0.55 : 0.95, needsReview: none || unsure, reason: none ? 'unmatched' : unsure ? 'low-confidence' : null, nfo: false },
    files: def.kind === 'show' ? def.seasons.reduce((a, b) => a + b, 0) : 1,
    tmdbConfigured: true,
  };
  return { view, reviewed: false };
}

function state(id: string): Extra | null {
  const have = states.get(id);
  if (have) return have;
  const def = find(id);
  if (!def || removed.has(id)) return null;
  const s = build(def);
  states.set(id, s);
  return s;
}

function candidates(q: string, kind: 'movie' | 'show'): MatchCandidate[] {
  const needle = q.trim().toLowerCase();
  const hits = allDefs().filter((d) => d.kind === kind && d.title.toLowerCase().includes(needle)).slice(0, 6);
  const out: MatchCandidate[] = hits.map((d) => ({ tmdbId: 5000 + allDefs().indexOf(d), title: d.title, year: d.year, overview: d.overview, poster: swatch(d.title, 185, 278) }));
  if (out.length === 0 && needle) {
    out.push({ tmdbId: 9001, title: q.trim(), year: 2001, overview: 'A film that matches what you typed.', poster: swatch(q, 185, 278) });
    out.push({ tmdbId: 9002, title: `${q.trim()} II`, year: 2004, overview: null, poster: null });
  }
  return out;
}

const images = (id: string): ImageChoices => ({
  posters: [1, 2, 3, 4, 5, 6].map((n) => ({ path: `/poster${n}.jpg`, thumb: swatch(`${id}p${n}`, 342, 513), width: 1000 + n * 100 })),
  backdrops: [1, 2, 3, 4].map((n) => ({ path: `/back${n}.jpg`, thumb: swatch(`${id}b${n}`, 780, 439), width: 1920 })),
  logos: [1, 2].map((n) => ({ path: `/logo${n}.png`, thumb: swatch(`${id}l${n}`, 300, 120), width: 500 })),
});

function lock(v: EditView, fields: EditField[]) {
  v.lockedFields = [...new Set([...v.lockedFields, ...fields])];
}

export function handleEdit(method: string, path: string, q: URLSearchParams, body: unknown): Reply | null {
  const b = (body ?? {}) as Record<string, unknown>;
  let m: RegExpExecArray | null;

  if (method === 'GET' && path === '/admin/review/matches') {
    const items: ReviewItem[] = [];
    for (const d of allDefs()) {
      const s = state(d.id);
      if (!s || s.reviewed || !s.view.match.needsReview) continue;
      const v = s.view;
      items.push({ titleId: v.id, kind: v.kind as 'movie' | 'show', title: v.title, year: v.year, reason: v.tmdbId == null ? 'unmatched' : 'low-confidence', confidence: v.match.confidence, tmdbId: v.tmdbId, poster: null, files: v.files, path: `${d.kind === 'show' ? 'TV' : 'Movies'}/${v.title.replace(/ /g, '.')}.${v.year ?? ''}.1080p.WEB-DL.mkv` });
    }
    items.sort((a, c) => Number(a.tmdbId != null) - Number(c.tmdbId != null) || (a.confidence ?? 0) - (c.confidence ?? 0));
    return ok({ total: items.length, threshold: 0.7, tmdbConfigured: true, items: items.slice(0, Number(q.get('limit')) || 50) });
  }

  if (method === 'POST' && (m = /^\/admin\/files\/([^/]+)\/split$/.exec(path))) {
    splits += 1;
    return ok({ titleId: `split-${splits}`, from: '0', title: `Split version ${m[1]}`, year: null });
  }

  if (!(m = /^\/admin\/titles\/([^/]+)\/(.+)$/.exec(path)) && !(m = /^\/admin\/titles\/([^/]+)()$/.exec(path))) return null;
  const id = m[1];
  const rest = m[2];
  const s = state(id);
  if (!s) return err(404, 'not_found', 'no such title');
  const v = s.view;

  if (method === 'GET' && rest === 'edit') return ok(v);

  if (method === 'PATCH' && rest === '') {
    const keys = Object.keys(b);
    if (keys.length === 0) return err(400, 'bad_request', 'nothing to change');
    for (const k of keys) if (!FIELDS.includes(k as EditField)) return err(400, 'bad_request', `unknown field ${k}`);
    if ('year' in b && b.year != null && (Number(b.year) < 1850 || Number(b.year) > 2200)) return err(400, 'bad_request', 'year must be between 1850 and 2200');
    if ('title' in b && !String(b.title ?? '').trim()) return err(400, 'bad_request', 'title cannot be empty');
    const rec = v as unknown as Record<string, unknown>;
    for (const k of keys) {
      if (k === 'title' && !('sortTitle' in b)) v.sortTitle = String(b.title).toLowerCase().replace(/^the /, '');
      rec[k] = b[k] ?? (k === 'genres' || k === 'studios' ? [] : null);
    }
    lock(v, keys as EditField[]);
    s.reviewed = true;
    v.match.needsReview = false;
    return ok(v);
  }

  if (method === 'POST' && rest === 'unlock') {
    const fields = (b.fields as string[]) ?? [];
    v.lockedFields = fields.includes('all') ? [] : v.lockedFields.filter((f) => !fields.includes(f));
    return ok(v);
  }

  if (method === 'GET' && rest === 'match/search') {
    const query = q.get('q') || v.title;
    return ok({ query, year: q.get('year') ? Number(q.get('year')) : null, kind: v.kind, results: candidates(query, v.kind as 'movie' | 'show') });
  }

  if (method === 'POST' && rest === 'match') {
    const tmdbId = Number(b.tmdbId);
    if (b.kind && b.kind !== v.kind) return err(400, 'bad_request', `this is a ${v.kind}, so pick a ${v.kind} result`);
    // Pretend one TMDB id is already attached to another title.
    if (tmdbId === 9002) return err(409, 'duplicate_match', 'Another title already has that TMDB id. Merge the two titles instead.', { titleId: allDefs().find((d) => d.id !== id && d.kind === v.kind)?.id ?? '1' });
    const pick = candidates(v.title, v.kind as 'movie' | 'show').find((c) => c.tmdbId === tmdbId) ?? allDefs().map((d) => ({ tmdbId: 5000 + allDefs().indexOf(d), title: d.title, year: d.year })).find((c) => c.tmdbId === tmdbId);
    if (!v.lockedFields.includes('title') && pick) v.title = pick.title;
    if (!v.lockedFields.includes('year') && pick) v.year = pick.year;
    v.tmdbId = tmdbId;
    lock(v, ['tmdbId']);
    v.match = { ...v.match, matched: true, source: 'manual', confidence: 1, needsReview: false, reason: null };
    return ok({ ...v, tmdbMatched: true });
  }

  if (method === 'POST' && rest === 'unmatch') {
    v.tmdbId = null;
    v.imdbId = null;
    v.lockedFields = v.lockedFields.filter((f) => f !== 'tmdbId');
    v.match = { ...v.match, matched: false, source: 'manual', confidence: null, needsReview: true, reason: 'unmatched' };
    s.reviewed = false;
    return ok(v);
  }

  if (method === 'POST' && rest === 'match/dismiss') {
    s.reviewed = true;
    v.match.needsReview = false;
    return ok(v);
  }

  if (method === 'POST' && rest === 'nfo') return ok({ ...v, nfoFound: false, nfoFields: [] });

  if (method === 'GET' && rest === 'images') return v.tmdbId == null ? err(409, 'conflict', 'this title is not matched to TMDB yet; fix the match first') : ok(images(id));

  if (method === 'POST' && rest === 'artwork') {
    const slot = String(b.slot) as 'poster' | 'backdrop' | 'logo';
    if (!['poster', 'backdrop', 'logo'].includes(slot)) return err(400, 'bad_request', 'bad slot');
    v[slot] = swatch(`${id}${String(b.tmdbPath)}`, 342, 513);
    lock(v, [slot]);
    return ok(v);
  }

  if (method === 'POST' && rest.startsWith('artwork/upload')) {
    const slot = (q.get('slot') ?? 'poster') as 'poster' | 'backdrop' | 'logo';
    v[slot] = swatch(`${id}upload${Date.now()}`, 342, 513);
    lock(v, [slot]);
    return ok(v);
  }

  if (method === 'POST' && rest === 'merge') {
    const into = String(b.into ?? '');
    const target = state(into);
    if (!target || into === id) return err(400, 'bad_request', 'cannot merge into that title');
    if (target.view.kind !== v.kind) return err(400, 'bad_request', 'only a movie into a movie, or a show into a show, can be merged');
    removed = new Set([...removed, id]);
    states.delete(id);
    target.view.files += v.files;
    return ok(target.view);
  }

  return null;
}
