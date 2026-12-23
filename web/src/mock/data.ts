import type { Art, Badge, ClientProfile, EpisodeCard, Hero, HomeData, Library, PlayMethod, PlayRequest, PlaySession, ServerStatus, TitleCard, TitleDetail, Version } from '../api/types';
import { API_BASE } from '../api/client';
import { downloadedSubtitles } from './subtitles';
import { MARKETING, FILMS, SHORTS, CAMINANDES_EPISODES, artUrls } from './marketing';

type LibId = 'shows' | 'movies' | 'anime';

export interface Def {
  id: string;
  lib: LibId;
  kind: 'show' | 'movie';
  title: string;
  year: number;
  endYear?: number;
  badge: Badge;
  bg: string;
  ink: string;
  overview: string;
  genres: string[];
  tags: string[];
  /** episodes per season; empty for movies */
  seasons: number[];
  /** long-running anime numbered E1..En in a single season */
  absolute?: boolean;
  epMin: number;
  runtimeMin?: number;
  ready: boolean;
  /** resume point: season, episode, progress 0..1 */
  resume?: { s: number; e: number; p: number };
  epTitles?: Record<string, string>;
  /** real artwork (marketing mock set only); otherwise the card is flat colour */
  poster?: string;
  backdrop?: string;
}

const PAL: [string, string][] = [
  ['#E8DCC4', '#1B1B1B'], ['#B3263A', '#FFF4E6'], ['#7FB7E6', '#0D2A4A'], ['#2A1A14', '#F0B35A'], ['#1E3A3A', '#E7F6F2'],
  ['#F2E14C', '#14140F'], ['#2B2B2E', '#E5484D'], ['#F3C9B9', '#6B1F2A'], ['#0F1B2E', '#9CC5FF'], ['#F08A24', '#1A1206'],
  ['#2F6FD6', '#FFFFFF'], ['#D7E3EC', '#18324A'], ['#121212', '#F2F4F8'], ['#E9F0E1', '#23402B'], ['#B9E3F5', '#14304A'],
  ['#DCE7F0', '#2B3A55'], ['#1F2A44', '#F0B35A'], ['#F7D6DE', '#5B1F33'], ['#3B2A55', '#E6D9FF'], ['#16423C', '#BFF3E0'],
];

export function hash(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

const slug = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

const SAMPLE_OVERVIEW: Record<string, string> = {
  'one-piece': 'Monkey D. Luffy and the Straw Hat crew sail on toward the end of the Grand Line.',
  'the-office': 'A mockumentary about the employees of the Dunder Mifflin paper company in Scranton, Pennsylvania.',
};

function d(
  title: string, lib: LibId, kind: 'show' | 'movie', year: number, seasons: number[], opts: Partial<Def> & { pal?: number } = {},
): Def {
  const pal = PAL[opts.pal ?? hash(title) % PAL.length];
  const { pal: _p, ...rest } = opts;
  return {
    id: slug(title), lib, kind, title, year, badge: null, bg: pal[0], ink: pal[1],
    overview: SAMPLE_OVERVIEW[slug(title)] ?? `${title}: a sample entry served by the Tachyon mock API.`,
    genres: lib === 'anime' ? ['Animation', 'Action'] : kind === 'movie' ? ['Drama'] : ['Comedy'],
    tags: ['1080p', 'Dolby Digital 5.1'], seasons, epMin: 24, ready: true, ...rest,
  };
}

const featured: Def[] = [
  d('One Piece', 'anime', 'show', 1999, [1092], { absolute: true, badge: 'new-episode', bg: '#C8302A', ink: '#FFFFFF', genres: ['Anime', 'Adventure', 'Action'], epMin: 24, resume: { s: 1, e: 1092, p: 0.25 }, endYear: 2025, tags: ['1080p', 'HEVC', 'Opus 2.0'] }),
  d('The Office', 'shows', 'show', 2005, [6, 22, 23, 14, 26, 24, 24, 24, 23], { endYear: 2013, badge: 'binge-ready', bg: '#E8DCC4', ink: '#1B1B1B', genres: ['Comedy'], epMin: 26, resume: { s: 2, e: 5, p: 0.46 }, epTitles: { '2-3': 'Office Olympics', '2-4': 'The Fire', '2-5': 'Performance Review', '2-6': 'E-Mail Surveillance' } }),
  d('Detective Conan', 'anime', 'show', 1996, [1120], { absolute: true, badge: 'returning', bg: '#B3263A', ink: '#FFF4E6', epMin: 24, resume: { s: 1, e: 749, p: 0.62 }, genres: ['Anime', 'Mystery'] }),
  d('Bluey', 'shows', 'show', 2018, [52, 52, 52], { badge: 'returning', bg: '#7FB7E6', ink: '#0D2A4A', epMin: 14, resume: { s: 1, e: 21, p: 0.78 }, genres: ['Family', 'Animation'], tags: ['1080p', 'Stereo'] }),
  d('House of the Dragon', 'shows', 'show', 2022, [10, 10], { bg: '#2A1A14', ink: '#F0B35A', epMin: 53, resume: { s: 1, e: 3, p: 0.22 }, genres: ['Drama', 'Fantasy'], tags: ['2160p', 'Dolby Atmos'] }),
  d('Archer', 'shows', 'show', 2009, [10, 13, 13, 13, 13, 13, 8, 8, 8, 8, 8, 8, 8, 8], { bg: '#1E3A3A', ink: '#E7F6F2', epMin: 21, resume: { s: 4, e: 1, p: 0.15 }, genres: ['Comedy', 'Animation'] }),
  d('Hunter x Hunter', 'anime', 'show', 2011, [148], { absolute: true, badge: 'binge-ready', bg: '#F2E14C', ink: '#14140F', endYear: 2014 }),
  d('Berserk', 'anime', 'show', 1997, [25], { badge: 'binge-ready', bg: '#2B2B2E', ink: '#E5484D', endYear: 1998, genres: ['Anime', 'Dark Fantasy'] }),
  d('Akatsuki no Yona', 'anime', 'show', 2014, [24], { badge: 'binge-ready', bg: '#F3C9B9', ink: '#6B1F2A' }),
  d('Bungo Stray Dogs', 'anime', 'show', 2016, [61], { badge: 'returning', bg: '#0F1B2E', ink: '#9CC5FF' }),
  d('Dragon Ball Z Kai', 'anime', 'show', 2009, [167], { absolute: true, badge: 'binge-ready', bg: '#F08A24', ink: '#1A1206' }),
  d('Family Guy', 'shows', 'show', 1999, [7, 21, 22, 30, 18, 12, 22, 21, 18, 23, 22, 21, 20, 20, 20, 20, 20, 20], { badge: 'new-episode', bg: '#2F6FD6', ink: '#FFFFFF', epMin: 22 }),
  d('Two and a Half Men', 'shows', 'show', 2003, [24, 24, 24, 24, 19, 24, 15, 22, 24, 22, 22, 16], { badge: 'binge-ready', bg: '#D7E3EC', ink: '#18324A', endYear: 2015, epMin: 22 }),
  d('The Apothecary Diaries', 'anime', 'show', 2023, [48], { badge: 'new-series', bg: '#E9F0E1', ink: '#23402B' }),
  d('Mob Psycho 100', 'anime', 'show', 2016, [37], { badge: 'binge-ready', bg: '#B9E3F5', ink: '#14304A' }),
  d('Frieren', 'anime', 'show', 2023, [28], { badge: 'returning', bg: '#DCE7F0', ink: '#2B3A55', overview: 'After the hero party defeats the Demon King, the elf mage Frieren sets out to understand the humans she outlived.' }),
  d('Cowboy Bebop', 'anime', 'show', 1998, [26], { badge: 'binge-ready', bg: '#1F2A44', ink: '#F0B35A', endYear: 1999 }),
  d('Spy x Family', 'anime', 'show', 2022, [50], { badge: 'returning', bg: '#F7D6DE', ink: '#5B1F33' }),
  d('Severance', 'shows', 'show', 2022, [9, 10], { badge: 'returning', bg: '#16423C', ink: '#BFF3E0', epMin: 50, genres: ['Drama', 'Sci-Fi'] }),
  d('Arrival', 'movies', 'movie', 2016, [], { bg: '#3B2A55', ink: '#E6D9FF', runtimeMin: 116, genres: ['Sci-Fi', 'Drama'], tags: ['2160p', 'HDR10', 'Dolby Atmos'] }),
  d('Spirited Away', 'movies', 'movie', 2001, [], { bg: '#F08A24', ink: '#1A1206', runtimeMin: 125, genres: ['Animation', 'Fantasy'] }),
  d('Blade Runner 2049', 'movies', 'movie', 2017, [], { bg: '#2B2B2E', ink: '#F0B35A', runtimeMin: 164, genres: ['Sci-Fi'], tags: ['2160p', 'Dolby Vision'] }),
  d('Paddington 2', 'movies', 'movie', 2017, [], { bg: '#B3263A', ink: '#FFF4E6', runtimeMin: 103, genres: ['Family', 'Comedy'] }),
];

const WORDS_A = ['Silent', 'Golden', 'Midnight', 'Paper', 'Hollow', 'Velvet', 'Northern', 'Crimson', 'Electric', 'Lost', 'Distant', 'Quiet', 'Broken', 'Neon', 'Salt', 'Winter'];
const WORDS_B = ['Harbor', 'Signal', 'Garden', 'Orbit', 'Kingdom', 'Letters', 'Engine', 'Orchard', 'Tide', 'Empire', 'Station', 'Atlas', 'Lantern', 'Frontier', 'Archive', 'Meridian'];

function filler(lib: LibId, n: number): Def[] {
  const out: Def[] = [];
  for (let i = 0; i < n; i++) {
    const a = WORDS_A[(i * 7 + 3) % WORDS_A.length];
    const b = WORDS_B[(i * 5 + (i >> 4)) % WORDS_B.length];
    const title = `${a} ${b}${i >= 256 ? ` ${Math.floor(i / 256) + 1}` : ''}`;
    const year = 1985 + ((i * 11) % 40);
    const badge: Badge = lib === 'movies' ? null : (['binge-ready', 'returning', null, 'binge-ready', 'ended', null][i % 6] as Badge);
    if (lib === 'movies') out.push(d(title, lib, 'movie', year, [], { badge, runtimeMin: 80 + ((i * 13) % 80), genres: ['Drama'] }));
    else out.push(d(title, lib, 'show', year, [8 + (i % 3) * 4, 10 + (i % 4) * 2], { badge, epMin: lib === 'anime' ? 24 : 42, endYear: badge === 'ended' ? year + 4 : undefined }));
  }
  return out;
}

/** The marketing set: Blender open movies with their real posters (see marketing.ts). */
function marketingDefs(): Def[] {
  const films = FILMS.map((f) => d(f.title, 'movies', 'movie', f.year, [], {
    bg: f.bg, ink: '#FFFFFF', runtimeMin: f.runtimeMin, genres: f.genres, overview: f.overview, tags: ['1080p', 'Stereo'],
    resume: f.resume ? { s: 1, e: 1, p: f.resume } : undefined, ...artUrls(f.slug),
  }));
  const camin = d('Caminandes', 'shows', 'show', 2013, [3], {
    bg: '#5b4a3a', ink: '#FFFFFF', epMin: 3, endYear: 2016, badge: 'binge-ready', genres: ['Animation', 'Comedy', 'Family'], tags: ['1080p', 'Stereo'],
    overview: 'Three short films about Koro the llama and his attempts to get a meal.', epTitles: CAMINANDES_EPISODES, resume: { s: 1, e: 2, p: 0.4 }, ...artUrls('caminandes-llamigos'),
  });
  return [...films, camin];
}

const seen = new Set(featured.map((f) => f.id));
const DEFS: Def[] = MARKETING ? marketingDefs() : [...featured, ...filler('shows', 140), ...filler('movies', 170), ...filler('anime', 30)].filter((x) => {
  if (seen.has(x.id) && !featured.includes(x)) return false;
  seen.add(x.id);
  return true;
});
// Filler titles of different libraries must not collide on id.
const byId = new Map<string, Def>();
for (const x of DEFS) {
  let id = x.id;
  if (byId.has(id)) id = `${id}-${x.lib}`;
  x.id = id;
  byId.set(id, x);
}

// ---- mutable per-session state (progress, watched) -------------------------------------------------

type EpKey = string;
const position = new Map<EpKey, number>(); // ms
const watchedSet = new Set<EpKey>();
const addedOrder = new Map<string, number>();
DEFS.forEach((x, i) => addedOrder.set(x.id, i));
export const watchedTitles = new Set<string>();

function epId(def: Def, s: number, e: number) {
  return `${def.id}-s${s}e${e}`;
}

function epDurationMs(def: Def): number {
  return def.epMin * 60000;
}

for (const def of DEFS) {
  if (!def.resume) continue;
  const r = def.resume;
  if (def.kind === 'movie') position.set(def.id, Math.round((def.runtimeMin ?? 100) * 60000 * r.p));
  else position.set(epId(def, r.s, r.e), Math.round(epDurationMs(def) * r.p));
}

function artFor(def: Def): Art {
  return { poster: def.poster ?? null, backdrop: def.backdrop ?? null, thumb: null, bg: def.bg, ink: def.ink };
}

function isWatchedEp(def: Def, s: number, e: number): boolean {
  if (watchedSet.has(epId(def, s, e)) || watchedTitles.has(def.id)) return true;
  const r = def.resume;
  if (!r) return false;
  return s < r.s || (s === r.s && e < r.e);
}

function posOf(def: Def, s: number, e: number): number {
  return position.get(epId(def, s, e)) ?? 0;
}

const EP_A = ['The', 'A', 'Return of the', 'Beyond the', 'Night of the', 'Before the', 'Into the'];
const EP_B = ['Storm', 'Crossing', 'Reunion', 'Lantern', 'Deal', 'Harvest', 'Promise', 'Meeting', 'Letter', 'Bargain', 'Festival', 'Chase'];

function epTitle(def: Def, s: number, e: number): string {
  const custom = def.epTitles?.[`${s}-${e}`];
  if (custom) return custom;
  const h = hash(`${def.id}${s}.${e}`);
  return `${EP_A[h % EP_A.length]} ${EP_B[(h >>> 4) % EP_B.length]}`;
}

function epCode(def: Def, s: number, e: number): string {
  const p = (n: number) => (n < 10 ? `0${n}` : String(n));
  return def.absolute ? `E${e}` : `S${p(s)} E${p(e)}`;
}

function badgeOf(def: Def): Badge {
  return def.badge;
}

function metaOf(def: Def): string {
  if (def.kind === 'movie') {
    const m = def.runtimeMin ?? 100;
    return `${def.year} · ${m >= 60 ? `${Math.floor(m / 60)}h ${m % 60}m` : `${m}m`}`;
  }
  const n = def.seasons.reduce((a, b) => a + b, 0);
  return def.absolute || def.seasons.length === 1 ? `${n.toLocaleString('en-US')} eps` : `${def.seasons.length} seasons`;
}

/** The episode to resume or start next. */
function nextEp(def: Def): { s: number; e: number } | null {
  if (def.kind === 'movie') return null;
  if (def.resume) {
    const r = def.resume;
    const pos = posOf(def, r.s, r.e);
    return pos / epDurationMs(def) > 0.95 ? advance(def, r.s, r.e) : { s: r.s, e: r.e };
  }
  for (let s = 1; s <= def.seasons.length; s++) {
    for (let e = 1; e <= def.seasons[s - 1]; e++) {
      if (!isWatchedEp(def, s, e)) return { s, e };
    }
  }
  return { s: 1, e: 1 };
}

function advance(def: Def, s: number, e: number): { s: number; e: number } | null {
  if (e < def.seasons[s - 1]) return { s, e: e + 1 };
  if (s < def.seasons.length) return { s: s + 1, e: 1 };
  return null;
}

function progressOfShow(def: Def): number | null {
  if (def.kind === 'movie') {
    const p = position.get(def.id);
    return p ? p / ((def.runtimeMin ?? 100) * 60000) : null;
  }
  const n = nextEp(def);
  if (!n) return null;
  const p = posOf(def, n.s, n.e);
  return p ? p / epDurationMs(def) : null;
}

export function card(def: Def): TitleCard {
  return {
    id: def.id, kind: def.kind, title: def.title, year: def.year, badge: badgeOf(def), art: artFor(def),
    meta: metaOf(def), progress: progressOfShow(def), playable: true,
  };
}

function thumbArt(def: Def, e: number): Art {
  const h = hash(def.id + e);
  const shade = [0, -18, 14, -30][h % 4];
  const adj = (hex: string) => {
    const n = parseInt(hex.slice(1), 16);
    const ch = (v: number) => Math.max(0, Math.min(255, v + shade)).toString(16).padStart(2, '0');
    return `#${ch(n >> 16)}${ch((n >> 8) & 255)}${ch(n & 255)}`;
  };
  return { poster: null, backdrop: def.backdrop ?? null, thumb: def.backdrop ?? null, bg: adj(def.bg), ink: def.ink };
}

export function epCard(def: Def, s: number, e: number): EpisodeCard {
  const dur = epDurationMs(def);
  const pos = posOf(def, s, e);
  const watched = isWatchedEp(def, s, e);
  return {
    id: epId(def, s, e), kind: 'episode', title: epTitle(def, s, e), year: def.year, badge: null, art: thumbArt(def, e),
    meta: epCode(def, s, e), progress: watched ? 1 : pos ? pos / dur : null, playable: true,
    showId: def.id, showTitle: def.title, seasonNumber: def.absolute ? null : s, episodeNumber: def.absolute ? null : e,
    absoluteNumber: def.absolute ? e : null, code: epCode(def, s, e), durationMs: dur, positionMs: pos || null, watched,
    ready: def.ready && (e % 7 !== 0 || pos > 0), overview: MARKETING ? `Part ${e} of ${def.title}.` : `${def.title}: ${epTitle(def, s, e)}. A sample episode summary from the mock API.`,
  };
}

function nextCard(def: Def): EpisodeCard | null {
  const n = nextEp(def);
  return n ? epCard(def, n.s, n.e) : null;
}

// ---- public mock queries ---------------------------------------------------------------------------

export const LIBRARIES: Library[] = (() => {
  const count = (lib: LibId) => DEFS.filter((x) => x.lib === lib).length;
  const hasAnime = !MARKETING;
  const fmt = (n: number) => n.toLocaleString('en-US');
  return [
    { id: 'shows', name: 'Shows', kind: 'shows' as const, count: count('shows'), countLabel: fmt(count('shows')) },
    { id: 'movies', name: 'Movies', kind: 'movies' as const, count: count('movies'), countLabel: fmt(count('movies')) },
    ...(hasAnime ? [{ id: 'anime', name: 'Anime', kind: 'anime' as const, count: count('anime'), countLabel: fmt(count('anime')) }] : []),
    { id: 'music', name: 'Music', kind: 'music' as const, count: 2_100_000, countLabel: '2.1M' },
    { id: 'photos', name: 'Photos', kind: 'photos' as const, count: 88_000, countLabel: '88k' },
    { id: 'books', name: 'Books', kind: 'books' as const, count: 14_000, countLabel: '14k' },
    { id: 'courses', name: 'Courses', kind: 'courses' as const, count: 4, countLabel: '4' },
    { id: 'live', name: 'Live TV', kind: 'live' as const, count: 312, countLabel: '312' },
  ];
})();

export const STATUS: ServerStatus = {
  version: '0.1.0-mock',
  indexedBytes: 2.31e15,
  totalBytes: 2.34e15,
  sources: [
    { name: 'WebDAV A', online: true, latencyMs: 38 },
    { name: 'WebDAV B', online: true, latencyMs: 54 },
    { name: 'Local NAS', online: true, latencyMs: 2 },
    { name: 'Usenet mount', online: true, latencyMs: 120 },
  ],
  medianStartMs: 140,
};

function marketingHome(): HomeData {
  const sintel = byId.get('sintel')!;
  const cont = DEFS.filter((x) => x.resume).map((x) => (x.kind === 'movie' ? card(x) : epCard(x, x.resume!.s, x.resume!.e)));
  const pick = (f: (x: Def) => boolean) => DEFS.filter(f).sort((a, b) => b.year - a.year).map(card);
  return {
    // The hero shows the poster on phones, so it gets a version without the credit lines.
    hero: { ...card(sintel), art: { ...card(sintel).art, poster: '/mock-art/sintel-hero.webp' }, overview: sintel.overview, label: 'Featured', next: null },
    rows: [
      { id: 'continue', title: 'Continue watching', style: 'landscape', items: cont },
      { id: 'recently-added', title: 'Recently added', style: 'poster', items: pick((x) => x.kind === 'movie') },
      { id: 'short-films', title: 'Short films', style: 'poster', items: pick((x) => SHORTS.has(x.id)) },
      { id: 'fantasy', title: 'Fantasy and sci-fi', style: 'poster', items: pick((x) => x.genres.some((g) => g === 'Fantasy' || g === 'Sci-Fi')) },
    ],
  };
}

export function home(): HomeData {
  if (MARKETING) return marketingHome();
  const cont = DEFS.filter((x) => x.resume).map((x) => epCard(x, x.resume!.s, x.resume!.e));
  const pick = (f: (x: Def) => boolean, n: number) => DEFS.filter(f).slice(0, n).map(card);
  const one = byId.get('one-piece')!;
  const next = nextCard(one);
  const hero: Hero = {
    ...card(one),
    overview: `${one.overview} You stopped 6 minutes into the last episode.`,
    label: 'New episode',
    next,
  };
  return {
    hero,
    rows: [
      { id: 'continue', title: 'Continue watching', style: 'landscape', items: cont },
      { id: 'recently-added:anime', title: 'Recently added', style: 'poster', items: pick((x) => x.lib === 'anime' && x.id !== 'one-piece' && x.id !== 'detective-conan', 14) },
      { id: 'binge-ready', title: 'Binge ready', style: 'poster', items: pick((x) => x.badge === 'binge-ready' && x.lib === 'shows', 14) },
      { id: 'movies', title: 'Movies', style: 'poster', items: pick((x) => x.lib === 'movies', 14) },
      { id: 'returning', title: 'Returning series', style: 'poster', items: pick((x) => x.badge === 'returning' && !x.resume, 14) },
    ],
  };
}

export function titles(libId: string, filter: string, sort: string, limit: number, cursor: string | null) {
  let list = DEFS.filter((x) => x.lib === libId);
  if (filter === 'unwatched') list = list.filter((x) => !x.resume);
  else if (filter === 'in-progress') list = list.filter((x) => x.resume);
  else if (filter === 'binge-ready') list = list.filter((x) => x.badge === 'binge-ready');
  else if (filter === 'returning') list = list.filter((x) => x.badge === 'returning' || x.badge === 'new-episode');
  const cmp: Record<string, (a: Def, b: Def) => number> = {
    added: (a, b) => (addedOrder.get(a.id) ?? 0) - (addedOrder.get(b.id) ?? 0),
    title: (a, b) => a.title.localeCompare(b.title),
    year: (a, b) => b.year - a.year,
    released: (a, b) => b.year - a.year || a.title.localeCompare(b.title),
  };
  list = [...list].sort(cmp[sort] ?? cmp.added);
  const start = cursor ? Number(cursor) || 0 : 0;
  const slice = list.slice(start, start + limit);
  const end = start + slice.length;
  return { items: slice.map(card), nextCursor: end < list.length ? String(end) : null };
}

export function find(id: string): Def | undefined {
  return byId.get(id);
}

export function parseEp(id: string): { def: Def; s: number; e: number } | null {
  const m = /^(.*)-s(\d+)e(\d+)$/.exec(id);
  if (!m) return null;
  const def = byId.get(m[1]);
  return def ? { def, s: Number(m[2]), e: Number(m[3]) } : null;
}

export function parseSeason(id: string): { def: Def; s: number } | null {
  const m = /^(.*)-s(\d+)$/.exec(id);
  if (!m) return null;
  const def = byId.get(m[1]);
  return def && def.seasons[Number(m[2]) - 1] ? { def, s: Number(m[2]) } : null;
}

export function seasonCards(def: Def): TitleCard[] {
  return def.seasons.map((n, i) => ({
    id: `${def.id}-s${i + 1}`, kind: 'season' as const, title: `Season ${i + 1}`, year: def.year + i, badge: null, art: artFor(def),
    meta: `${n} eps`, progress: null, playable: true,
  }));
}

export function episodesOf(def: Def, s: number): EpisodeCard[] {
  const n = def.seasons[s - 1] ?? 0;
  return Array.from({ length: n }, (_, i) => epCard(def, s, i + 1));
}

/** Mock copies of a title: movies get three (one an edition), the rest are single-file. */
export function versionsOf(def: Def): Version[] {
  if (def.kind !== 'movie') return [];
  if (MARKETING) {
    const base = (n: number, label: string, source: string, size: number, score: number, resolution: number, preferred: boolean): Version => ({
      fileId: `${def.id}-f${n}`, label, edition: null, source, storage: 'seedbox-a', size, score, resolution, hdr: null, videoCodec: 'h264', audioChannels: n === 1 ? 6 : 2, atmos: false,
      bitrateKbps: Math.round((size * 8) / ((def.runtimeMin ?? 10) * 60) / 1000), preferred,
    });
    return [base(1, '4K · Open master · 5.1', 'webdl', 2_100_000_000, 700, 2160, true), base(2, '1080p · MP4 · Stereo', 'webdl', 380_000_000, 560, 1080, false)];
  }
  const mk = (n: number, label: string, edition: string | null, source: string, size: number, score: number, resolution: number, preferred: boolean): Version => ({
    fileId: `${def.id}-f${n}`, label, edition, source, storage: n === 3 ? 'nas-local' : 'seedbox-a', size, score, resolution, hdr: resolution === 2160 ? 'hdr10' : null, videoCodec: resolution === 2160 ? 'hevc' : 'h264',
    audioChannels: n === 1 ? 8 : 6, atmos: n === 1, bitrateKbps: Math.round((size * 8) / 7200 / 1000), preferred,
  });
  return [
    mk(1, '4K HDR10 · Remux · Atmos', null, 'remux', 58_200_000_000, 905, 2160, true),
    mk(2, '1080p · WEB-DL · 5.1', null, 'webdl', 6_400_000_000, 560, 1080, false),
    mk(3, "Director's Cut · 1080p · Blu-ray · 5.1", "Director's Cut", 'bluray', 14_900_000_000, 520, 1080, false),
  ];
}

export function detail(def: Def): TitleDetail {
  const eps = def.seasons.reduce((a, b) => a + b, 0);
  const readyCount = def.kind === 'movie' ? 1 : def.ready ? eps - Math.floor(eps / 7) : 0;
  return {
    ...card(def),
    overview: def.overview,
    genres: def.genres,
    runtimeMs: (def.kind === 'movie' ? def.runtimeMin ?? 100 : def.epMin) * 60000,
    firstAired: `${def.year}-01-01T00:00:00Z`,
    lastAired: def.endYear ? `${def.endYear}-12-31T00:00:00Z` : null,
    seasonCount: def.kind === 'movie' ? null : def.seasons.length,
    episodeCount: def.kind === 'movie' ? null : eps,
    readyCount,
    tags: def.tags,
    next: nextCard(def),
    seasons: def.absolute ? [] : seasonCards(def),
    versions: versionsOf(def),
  };
}

export function search(q: string): TitleCard[] {
  const needle = q.trim().toLowerCase();
  if (!needle) return [];
  return DEFS.filter((x) => x.title.toLowerCase().includes(needle)).slice(0, 60).map(card);
}

export function setWatched(id: string, watched: boolean): boolean {
  const ep = parseEp(id);
  if (ep) {
    const k = epId(ep.def, ep.s, ep.e);
    if (watched) watchedSet.add(k);
    else {
      watchedSet.delete(k);
      position.delete(k);
    }
    return true;
  }
  const def = byId.get(id);
  if (!def) return false;
  if (watched) watchedTitles.add(id);
  else {
    watchedTitles.delete(id);
    def.resume = undefined;
  }
  return true;
}

export function mediaUrl(): string {
  let u = '';
  try {
    u = new URLSearchParams(window.location.search).get('media') || window.localStorage.getItem('tachyon.mockMedia') || '';
  } catch {
    /* ignore */
  }
  return u || (import.meta.env.VITE_MOCK_MEDIA_URL as string | undefined) || 'mock:no-media';
}

const sessions = new Map<string, { titleId: string; def: Def; s: number; e: number; movie: boolean }>();
let sessionSeq = 1;

/** What the mock says about how a title would play for a client profile (the file is always HEVC + AC-3/AAC in MKV). */
export function mockDecision(profile: ClientProfile | undefined, audioIndex?: number, subtitleIndex?: number): { method: PlayMethod; reasons: string[] } {
  if (!profile) return { method: 'direct', reasons: [] };
  const has = (list: string[], v: string) => list.length === 0 || list.includes(v);
  const hard: string[] = [];
  const soft: string[] = [];
  if (!has(profile.videoCodecs, 'hevc')) hard.push('video codec hevc is not supported by the client');
  if (subtitleIndex === 6 && !profile.subtitles.includes('pgs')) hard.push('PGS subtitles must be burned in');
  if (!has(profile.containers, 'mkv')) soft.push('container mkv is not supported by the client');
  if (audioIndex !== undefined && audioIndex !== 1) soft.push(`audio track ${audioIndex} selected`);
  if (hard.length) return { method: 'transcode', reasons: [...hard, ...soft] };
  if (soft.length) return { method: 'remux', reasons: soft };
  return { method: 'direct', reasons: [] };
}

export function play(id: string, req?: PlayRequest): PlaySession | null {
  let def: Def | undefined;
  let s = 1;
  let e = 1;
  let movie = false;
  const ep = parseEp(id);
  if (ep) ({ def, s, e } = ep);
  else {
    def = byId.get(id);
    if (!def) return null;
    if (def.kind === 'movie') movie = true;
    else {
      const n = nextEp(def) ?? { s: 1, e: 1 };
      s = n.s;
      e = n.e;
    }
  }
  if (!def) return null;
  const sid = `sess-${sessionSeq++}`;
  sessions.set(sid, { titleId: id, def, s, e, movie });
  const durationMs = movie ? (def.runtimeMin ?? 100) * 60000 : epDurationMs(def);
  const startMs = movie ? position.get(def.id) ?? 0 : posOf(def, s, e);
  const nxt = movie ? null : advance(def, s, e);
  const anime = def.lib === 'anime';
  const title = movie ? card(def) : epCard(def, s, e);
  const decision = mockDecision(req?.profile, req?.audioIndex, req?.subtitleIndex);
  const vtt = (text: string) => `data:text/vtt;charset=utf-8,${encodeURIComponent(`WEBVTT\n\n00:00:01.000 --> 00:00:30.000\n${text}\n`)}`;
  return {
    id: sid, title, url: mediaUrl(), mime: 'video/mp4', container: 'mp4', startMs: req?.startMs ?? startMs, durationMs,
    ready: movie ? true : (title as EpisodeCard).ready,
    tracks: [
      { index: 0, type: 'video', codec: 'hevc', language: null, title: null, default: true },
      { index: 1, type: 'audio', codec: 'aac', language: anime ? 'jpn' : 'eng', title: anime ? 'Japanese 2.0' : 'English 5.1', default: true },
      { index: 2, type: 'audio', codec: 'ac3', language: anime ? 'eng' : 'spa', title: anime ? 'English 2.0 (dub)' : 'Spanish 2.0', default: false },
      { index: 3, type: 'subtitle', codec: 'subrip', language: 'eng', title: 'English', default: anime },
      { index: 4, type: 'subtitle', codec: 'ass', language: 'eng', title: 'English (signs & songs)', default: false },
      { index: 5, type: 'subtitle', codec: 'subrip', language: 'spa', title: 'Spanish', default: false },
      { index: 6, type: 'subtitle', codec: 'pgs', language: 'eng', title: 'English (picture)', default: false },
    ],
    video: { codec: 'hevc', width: 1920, height: 1080, bitrateKbps: 4100 },
    sourceLabel: 'WebDAV · indexed',
    fileId: (versionsOf(def).find((v) => v.fileId === req?.fileId) ?? versionsOf(def)[0])?.fileId,
    versions: versionsOf(def).length > 1 ? versionsOf(def) : undefined,
    next: nxt ? epCard(def, nxt.s, nxt.e) : null,
    // The mock has one plain video file: it reports the decision a real server would make,
    // but there is no HLS to play, so hlsUrl stays null and the file plays as it is.
    method: decision.method,
    hlsUrl: null,
    reasons: decision.reasons,
    subtitles: [
      { index: 3, language: 'eng', title: 'English', codec: 'subrip', url: vtt('English subtitle (mock)'), external: false, forced: false, default: anime },
      { index: 4, language: 'eng', title: 'English (signs & songs)', codec: 'ass', url: vtt('Signs and songs (mock)'), external: false, forced: false, default: false },
      { index: 5, language: 'spa', title: 'Spanish', codec: 'subrip', url: vtt('Subtitulo en espanol (mock)'), external: false, forced: false, default: false },
      { index: 1000, language: 'eng', title: null, codec: 'srt', url: vtt('Sidecar file subtitle (mock)'), external: true, forced: false, default: false },
      // OpenSubtitles downloads for this title (index 2000 and up)
      ...downloadedSubtitles(id),
      { index: 2500, language: 'fre', title: 'AI subtitles', codec: 'webvtt', url: `${API_BASE}/ai/subtitles/${sid}/ai.vtt`, external: true, forced: false, default: false, generated: 'ai-transcription', state: 'pending' },
    ],
  };
}

export function recordProgress(sid: string, positionMs: number): boolean {
  const s = sessions.get(sid);
  if (!s) return false;
  const key = s.movie ? s.def.id : epId(s.def, s.s, s.e);
  position.set(key, positionMs);
  if (!s.movie) s.def.resume = { s: s.s, e: s.e, p: positionMs / epDurationMs(s.def) };
  return true;
}

/** Every mock title, for the lists mock. */
export const allDefs = (): Def[] => DEFS;
export const cardOf = card;
