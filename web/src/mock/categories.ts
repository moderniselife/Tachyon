// Mock categories and New & Hot's For you, built from the mock library.
import * as db from './data';
import { mockCharts } from './charts';
import type { TitleCard } from '../api/types';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const cards = (lib: string, n: number, skip = 0): TitleCard[] => db.titles(lib, 'all', 'added', n + skip, null).items.slice(skip, skip + n);

const GROUPS = [
  { id: 'genres', name: 'Genres', items: [['action', 'Action', 412], ['anime', 'Anime', 96], ['comedies', 'Comedies', 688], ['crime', 'Crime', 503], ['documentaries', 'Documentaries', 221], ['dramas', 'Dramas', 1204], ['fantasy', 'Fantasy', 187], ['horror', 'Horror', 240], ['kids', 'Kids & family', 310], ['reality', 'Reality', 84], ['romance', 'Romance', 266], ['scifi', 'Sci-fi', 298], ['thrillers', 'Thrillers', 455]] },
  { id: 'moods', name: 'Moods', items: [['feel-good', 'Feel-good', 320], ['gritty', 'Gritty', 140], ['mind-bending', 'Mind-bending', 88], ['witty', 'Witty', 120], ['edge-of-your-seat', 'Edge of your seat', 260], ['heartfelt', 'Heartfelt', 190], ['dark', 'Dark', 230], ['quirky', 'Quirky', 44]] },
  { id: 'madeIn', name: 'Made in', items: [['australia', 'Australia', 142], ['britain', 'Britain', 388], ['korea', 'Korea', 61], ['japan', 'Japan', 118], ['spain', 'Spain', 47], ['france', 'France', 73], ['scandinavia', 'Scandinavia', 39], ['india', 'India', 52]] },
  { id: 'length', name: 'How long you have', items: [['under-90', 'Movies under 90 minutes', 96], ['over-2-hours', 'Over 2 hours', 180], ['30-minute-laughs', '30-minute laughs', 77], ['one-night', 'Watch in one night', 24], ['one-weekend', 'Watch in one weekend', 58], ['limited-series', 'Limited series', 66]] },
  { id: 'collections', name: 'Collections', items: [['80s', "Totally awesome '80s", 210], ['90s', "Nostalgic '90s", 340], ['book-adaptations', 'Book adaptations', 280], ['true-crime', 'True crime', 64], ['stand-up', 'Stand-up', 31], ['acclaimed', 'Award winners', 150], ['superheroes', 'Superheroes', 72], ['hidden-gems', 'Hidden gems', 118]] },
].map((g) => ({ id: g.id, name: g.name, items: g.items.map(([id, name, count]) => ({ id: String(id), name: String(name), count: Number(count), hasChildren: g.id === 'genres' || g.id === 'moods' })) }));

const NAMES: Record<string, string> = Object.fromEntries(GROUPS.flatMap((g) => g.items.map((c) => [String(c.id), String(c.name)])).concat([
  ['gritty-crime-dramas', 'Gritty crime dramas'],
  ['british-tv', 'Binge-worthy British TV'],
]));

const req = (id: number, title: string, poster: string | null) => ({ mediaType: 'movie' as const, tmdbId: id, title, year: 2024, poster, requested: false });

export function homeExtras(rows: { id: string }[]) {
  const shows = cards('shows', 15, 5);
  const films = cards('movies', 15, 10);
  const posters = films.map((c) => c.art.poster);
  const extra = [
    { id: 'category:gritty-crime-dramas', title: 'Gritty crime dramas', style: 'poster', items: shows },
    { id: 'category:under-90', title: 'Movies under 90 minutes', style: 'poster', items: films },
    { id: 'category:british-tv', title: 'Binge-worthy British TV', style: 'poster', items: cards('shows', 15, 25) },
    { id: 'category:hidden-gems', title: 'Hidden gems', style: 'poster', items: cards('movies', 15, 30) },
    { id: 'category:80s', title: "Totally awesome '80s", style: 'poster', items: cards('movies', 15, 50) },
  ];
  const at = Math.max(1, rows.findIndex((r) => r.id === 'continue') + 1);
  return {
    rows: extra,
    at,
    about: {
      'category:gritty-crime-dramas': { subtitle: 'From your Crime and Drama picks', category: 'gritty-crime-dramas', tags: { [shows[1].id]: 'New episodes' }, requests: [req(9001, 'Something to ask for', posters[3])] },
      'category:under-90': { subtitle: 'Short enough for a weeknight', category: 'under-90', tags: Object.fromEntries(films.slice(0, 6).map((c, i) => [c.id, `${79 + i * 2} min`])) },
      'category:british-tv': { subtitle: 'Made in Britain, rated well', category: 'british-tv' },
      'category:hidden-gems': { subtitle: 'Rated highly, never played here', category: 'hidden-gems', requests: [req(9002, 'A hidden one', posters[5])] },
      'category:80s': { subtitle: 'Released 1980 to 1989', category: '80s' },
    },
    moods: {
      after: 'category:gritty-crime-dramas',
      title: 'In the mood for something…',
      tiles: [['feel-good', 'Feel-good', '#2B3B2E'], ['mind-bending', 'Mind-bending', '#2B2F4A'], ['edge-of-your-seat', 'Edge of your seat', '#47302A'], ['witty', 'Witty', '#3D3A24'], ['heartfelt', 'Heartfelt', '#46283A'], ['dark', 'Dark', '#25262C']].map(([category, name, color], i) => ({ category, name, color, art: films[i + 2].art })),
    },
    band: {
      after: 'category:gritty-crime-dramas',
      eyebrow: 'Collection',
      title: 'Watch in one weekend',
      subtitle: 'Short series you can finish by Sunday night',
      category: 'one-weekend',
      backdrop: shows[4].art.backdrop,
      items: cards('shows', 6, 40),
      details: Object.fromEntries(cards('shows', 6, 40).map((c, i) => [c.id, `${6 + i} episodes · ${5 + i} h`])),
    },
  };
}

export function handleCategories(method: string, path: string, q: URLSearchParams): Response | null {
  if (method !== 'GET') return null;
  if (path === '/categories') {
    const kind = q.get('kind');
    return json({ groups: kind === 'movies' ? GROUPS.map((g) => ({ ...g, items: g.items.filter((c) => !['30-minute-laughs', 'one-night', 'one-weekend', 'limited-series', 'reality'].includes(c.id)) })) : GROUPS });
  }
  if (path === '/categories/tree') {
    const parent = q.get('parent');
    if (q.get('q')) return json({ items: [{ id: 'thrillers.kw-heist', name: 'Heist', count: 9, path: ['Thrillers'], hasChildren: false }] });
    if (!parent) return json({ groups: GROUPS });
    const name = NAMES[parent.split('.').pop() ?? ''] ?? parent.split('.').pop()!.replace(/^kw-/, '');
    const kids = ['Heist', 'Prison break', 'Undercover'].map((n, i) => ({ id: `${parent}.kw-${n.toLowerCase().replace(' ', '-')}`, name: n, count: 30 - i * 8, hasChildren: parent.split('.').length < 3 }));
    return json({ parent: { id: parent, name, count: 120 }, items: parent.split('.').length >= 4 ? [] : kids, nextCursor: null });
  }
  const m = /^\/categories\/([^/]+)$/.exec(path);
  if (m) {
    const id = decodeURIComponent(m[1]);
    const name = NAMES[id];
    if (!name) return json({ error: { code: 'not_found', message: 'no such category' } }, 404);
    const lib = q.get('kind') === 'shows' ? 'shows' : 'movies';
    const limit = Number(q.get('limit') ?? 24);
    const offset = Number(q.get('cursor') ?? 0);
    const all = cards(lib, 96, 0);
    const items = (q.get('with') ? all.slice(0, 20) : all).slice(offset, offset + limit);
    return json({
      id, name,
      description: id === 'gritty-crime-dramas' ? 'Gangsters, detectives and the people who cross them.' : `Everything ${name.toLowerCase()} on the server.`,
      libraryCount: q.get('with') ? 20 : 96, requestCount: 41,
      only: id === 'under-90' ? 'movies' : undefined,
      narrow: [['british', 'British', 22], ['gangsters', 'Gangsters', 18], ['detectives', 'Detectives', 15], ['heists', 'Heists', 9], ['true-events', 'Based on true events', 8], ['korean', 'Korean', 6]].map(([id2, n, c]) => ({ id: id2, name: n, count: c })),
      items,
      nextCursor: offset + limit < (q.get('with') ? 20 : 96) ? String(offset + limit) : null,
      toRequest: offset === 0 ? cards('movies', 6, 40).map((c, i) => req(9100 + i, c.title, c.art.poster)) : [],
    });
  }
  if (path === '/new-hot') {
    const shows = cards('shows', 8, 3);
    const films = cards('movies', 8, 12);
    const chart = mockCharts(q.get('region')).charts[0];
    const today = new Date();
    const day = (n: number) => { const d = new Date(today); d.setDate(d.getDate() + n); return d.toISOString().slice(0, 10); };
    const days = Number(q.get('days') ?? 7);
    const coming = [
      { date: day(1), title: shows[0].title, reason: 'You watched season 1', tags: 'Gritty · Crime · British', backdrop: shows[0].art.backdrop, titleId: shows[0].id, mediaType: 'tv', tmdbId: null, action: 'remind' },
      { date: day(2), title: shows[1].title, reason: 'Arrives on its own: you asked for it', tags: 'Thriller · Edge of your seat', backdrop: shows[1].art.backdrop, mediaType: 'tv', tmdbId: 8001, action: 'requested' },
      { date: day(4), title: films[0].title, reason: `Like ${films[1].title}, which you finished`, tags: 'Mind-bending · Sci-fi', backdrop: films[0].art.backdrop, mediaType: 'movie', tmdbId: 8002, action: 'request' },
      ...(days > 7 ? [{ date: day(18), title: films[2].title, reason: `Like ${films[3].title}, which you finished`, tags: 'Comedy', backdrop: films[2].art.backdrop, mediaType: 'movie', tmdbId: 8003, action: 'request' }] : []),
    ];
    return json({
      region: 'AU', regionName: 'Australia', chip: q.get('chip') ?? 'all',
      chips: [['all', 'All'], ['shows', 'Shows'], ['movies', 'Movies'], ['crime', 'Crime'], ['comedy', 'Comedy'], ['anime', 'Anime'], ['reality', 'Reality'], ['documentary', 'Documentaries'], ['family', 'Kids']].map(([id, name]) => ({ id, name })),
      coming,
      top: { title: 'Top 10 crime shows in Australia', subtitle: 'This week, across Netflix, Stan, Binge and Prime Video', items: chart.items.slice(0, 10).map((it, i) => ({ rank: i + 1, item: it, status: it.titleId ? 'library' : i % 3 === 0 ? 'requested' : 'none', detail: it.mediaType === 'tv' ? 'Series · Season 2' : `Film · ${it.year ?? 2025}` })) },
      watching: shows.slice(2, 7).map((card, i) => ({ card, people: 6 - i })),
      arrived: [...films.slice(4, 6).map((card) => ({ card, tag: 'New' })), { card: shows[7], tag: 'New episodes' }],
    });
  }
  return null;
}
