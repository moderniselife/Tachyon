// Mock of collections, watchlist, favourites, ratings, playlists, queues and the admin collection editor.
import * as db from './data';
import type { CollectionSummary, EpisodeCard, PlaylistDetail, PlaylistSummary, PlayQueue, TitleCard } from '../api/types';
import { MISSING_FILMS } from './people';
import { MARKETING } from './marketing';
import type { AdminCollection, BadgeConfig, CollectionRules } from '../admin/types';

type Reply = { status: number; body?: unknown };
const ok = (body?: unknown): Reply => ({ status: body === undefined ? 204 : 200, body });
const err = (status: number, message: string): Reply => ({ status, body: { error: { code: status === 404 ? 'not_found' : 'bad_request', message } } });
type Card = TitleCard | EpisodeCard;

const watchlist: string[] = (MARKETING ? ['cosmos-laundromat', 'charge'] : ['dune', 'severance']).filter((id) => db.find(id));
const favorites = new Set<string>();
const ratings = new Map<string, number>();

interface Coll { id: string; name: string; description: string | null; kind: 'smart' | 'manual' | 'tmdb'; rules: CollectionRules; pinned: boolean; pos: number; titleIds: string[] }
let seq = 10;
const colls: Coll[] = MARKETING ? [{ id: '1', name: 'Blender open movies', description: 'Films made in the open by the Blender Foundation.', kind: 'smart', rules: { kind: 'movie', sort: 'year' }, pinned: false, pos: 0, titleIds: [] }] : [
  { id: '1', name: 'Binge ready', description: 'Finished series, ready to watch end to end.', kind: 'smart', rules: { kind: 'show', status: ['Ended'], sort: 'rating' }, pinned: true, pos: 0, titleIds: [] },
  { id: '3', name: 'Blade Runner Collection', description: 'Replicants and the people who hunt them.', kind: 'tmdb', rules: { titleRegex: '^Blade Runner', kind: 'movie', sort: 'year' }, pinned: false, pos: 2, titleIds: [] },
  { id: '2', name: 'Recent anime', description: null, kind: 'smart', rules: { addedWithinDays: 30, sort: 'added', limit: 20 }, pinned: false, pos: 1, titleIds: [] },
];

const matches = (r: CollectionRules): Card[] => {
  let out = db.allDefs().filter((d) => (!r.kind || d.kind === r.kind) && (!r.genres?.length || d.genres.some((g) => r.genres!.some((x) => x.toLowerCase() === g.toLowerCase()))) && (r.yearMin == null || d.year >= r.yearMin) && (r.yearMax == null || d.year <= r.yearMax));
  if (r.titleRegex) {
    try {
      const re = new RegExp(r.titleRegex, 'i');
      out = out.filter((d) => re.test(d.title));
    } catch {
      throw new Error('That title pattern is not a valid regular expression.');
    }
  }
  if (r.sort === 'title') out = out.slice().sort((a, b) => a.title.localeCompare(b.title));
  return out.slice(0, r.limit ?? 500).map(db.cardOf);
};
const itemsOf = (c: Coll): Card[] => (c.kind === 'manual' ? c.titleIds.map((id) => db.find(id)).filter((d): d is NonNullable<typeof d> => !!d).map(db.cardOf) : matches(c.rules));
const arts = (items: Card[]) => items.slice(0, 4).map((i) => i.art);
const summary = (c: Coll): CollectionSummary => {
  const items = itemsOf(c);
  return { id: c.id, name: c.name, description: c.description, kind: c.kind, pinned: c.pinned, count: items.length, art: arts(items) };
};
const adminView = (c: Coll): AdminCollection => ({ id: c.id, name: c.name, description: c.description, kind: c.kind, rules: c.rules, pinned: c.pinned, homePosition: c.pos, count: itemsOf(c).length, titleIds: c.titleIds });
const sorted = () => colls.slice().sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.pos - b.pos);

export const homeRows = () => [
  ...(watchlist.length ? [{ id: 'watchlist', title: 'Watchlist', style: 'poster' as const, items: watchlist.map((id) => db.find(id)).filter((d): d is NonNullable<typeof d> => !!d).map(db.cardOf) }] : []),
  ...sorted().filter((c) => c.pinned).map((c) => ({ id: `collection:${c.id}`, title: c.name, style: 'poster' as const, items: itemsOf(c).slice(0, 20) })),
];

const lists: { id: string; name: string; description: string | null; itemIds: { itemId: string; titleId: string }[] }[] = [{ id: 'pl1', name: 'Weekend picks', description: null, itemIds: [{ itemId: 'i1', titleId: 'dune' }, { itemId: 'i2', titleId: 'severance' }].filter((x) => db.find(x.titleId)) }];
const playlistView = (p: (typeof lists)[number]): PlaylistDetail => {
  const items = p.itemIds.map((i) => ({ itemId: i.itemId, title: db.cardOf(db.find(i.titleId)!) }));
  return { id: p.id, name: p.name, description: p.description, count: items.length, durationMs: items.length * 2 * 3600_000, art: arts(items.map((i) => i.title)), items };
};
const playlistSummary = (p: (typeof lists)[number]): PlaylistSummary => {
  const { items: _items, ...rest } = playlistView(p);
  return rest;
};

const queues = new Map<string, { items: Card[]; index: number; shuffle: boolean }>();
const queueView = (id: string): PlayQueue => {
  const q = queues.get(id)!;
  return { id, index: q.index, count: q.items.length, shuffle: q.shuffle, items: q.items };
};

const badgeDefaults: BadgeConfig = {
  rules: [
    { badge: 'new-episode', enabled: true, withinDays: 7, minGapDays: 1, statuses: [] },
    { badge: 'new-series', enabled: true, withinDays: 14, statuses: [] },
    { badge: 'binge-ready', enabled: true, statuses: ['Ended', 'Canceled'] },
    { badge: 'returning', enabled: true, statuses: ['Returning Series', 'Continuing'] },
  ],
  tags: { resolution: true, hdr: true, audio: true, minHeight4k: 2000 },
};
let badgeConfig: BadgeConfig = structuredClone(badgeDefaults);

export function handleLists(method: string, path: string, q: URLSearchParams, body: unknown): Reply | null {
  const b = (body ?? {}) as Record<string, any>; // eslint-disable-line @typescript-eslint/no-explicit-any
  let m: RegExpExecArray | null;

  if (method === 'GET' && path === '/marks') return ok({ watchlist: [...watchlist], favorites: [...favorites], ratings: Object.fromEntries(ratings) });
  if (method === 'GET' && path === '/watchlist') return ok({ items: watchlist.map((id) => db.find(id)).filter(Boolean).map((d) => db.cardOf(d!)).filter((c) => !q.get('kind') || q.get('kind') === 'all' || c.kind === q.get('kind')), nextCursor: null });
  if ((m = /^\/titles\/([^/]+)\/(watchlist|favorite|rating)$/.exec(path)) && ['PUT', 'DELETE'].includes(method)) {
    const [, id, what] = m;
    if (!db.find(id)) return err(404, 'Title not found');
    const on = method === 'PUT';
    if (what === 'watchlist') {
      const i = watchlist.indexOf(id);
      if (on && i < 0) watchlist.unshift(id);
      if (!on && i >= 0) watchlist.splice(i, 1);
    } else if (what === 'favorite') {
      if (on) favorites.add(id);
      else favorites.delete(id);
    } else if (on) {
      const r = Number(b.rating);
      if (!Number.isInteger(r) || r < 1 || r > 10) return err(400, 'Rating must be 1 to 10');
      ratings.set(id, r);
    } else ratings.delete(id);
    return ok();
  }
  if (method === 'GET' && path === '/favorites') return ok({ items: [...favorites].map((id) => db.cardOf(db.find(id)!)), nextCursor: null });

  if (method === 'GET' && path === '/collections') return ok(sorted().map(summary));
  if (method === 'GET' && (m = /^\/collections\/([^/]+)$/.exec(path))) {
    const c = colls.find((x) => x.id === m![1]);
    return c ? ok(c.kind === 'tmdb' ? { ...summary(c), missing: MISSING_FILMS } : summary(c)) : err(404, 'Collection not found');
  }
  if (method === 'GET' && (m = /^\/collections\/([^/]+)\/titles$/.exec(path))) {
    const c = colls.find((x) => x.id === m![1]);
    if (!c) return err(404, 'Collection not found');
    const all = itemsOf(c);
    const off = Number(q.get('cursor')) || 0;
    const limit = Number(q.get('limit')) || 60;
    return ok({ items: all.slice(off, off + limit), nextCursor: off + limit < all.length ? String(off + limit) : null });
  }

  if (method === 'GET' && path === '/playlists') return ok(lists.map(playlistSummary));
  if (method === 'POST' && path === '/playlists') {
    if (!String(b.name ?? '').trim()) return err(400, 'A playlist needs a name');
    const p = { id: `pl${++seq}`, name: String(b.name).trim(), description: null, itemIds: [] as { itemId: string; titleId: string }[] };
    for (const t of (b.titleIds ?? []) as string[]) if (db.find(t)) p.itemIds.push({ itemId: `i${++seq}`, titleId: t });
    lists.push(p);
    return { status: 201, body: playlistView(p) };
  }
  if ((m = /^\/playlists\/([^/]+)(?:\/(items|order)(?:\/([^/]+))?)?$/.exec(path))) {
    const p = lists.find((x) => x.id === m![1]);
    if (!p) return err(404, 'Playlist not found');
    const [, , sub, item] = m;
    if (!sub) {
      if (method === 'GET') return ok(playlistView(p));
      if (method === 'PATCH') {
        if (typeof b.name === 'string' && b.name.trim()) p.name = b.name.trim();
        return ok(playlistView(p));
      }
      if (method === 'DELETE') {
        lists.splice(lists.indexOf(p), 1);
        return ok();
      }
    } else if (sub === 'items' && method === 'POST') {
      for (const t of (b.titleIds ?? []) as string[]) if (db.find(t)) p.itemIds.push({ itemId: `i${++seq}`, titleId: t });
      return ok(playlistView(p));
    } else if (sub === 'items' && method === 'DELETE' && item) {
      p.itemIds = p.itemIds.filter((i) => i.itemId !== item);
      return ok();
    } else if (sub === 'order' && method === 'PUT') {
      const order = (b.itemIds ?? []) as string[];
      p.itemIds.sort((a, c) => order.indexOf(a.itemId) - order.indexOf(c.itemId));
      return ok(playlistView(p));
    }
  }

  if (method === 'POST' && path === '/queues') {
    let items: Card[] = [];
    if (b.playlistId) items = lists.find((l) => l.id === b.playlistId)?.itemIds.map((i) => db.cardOf(db.find(i.titleId)!)) ?? [];
    else if (b.collectionId) items = colls.find((c) => c.id === b.collectionId) ? itemsOf(colls.find((c) => c.id === b.collectionId)!) : [];
    else if (Array.isArray(b.titleIds)) items = (b.titleIds as string[]).map((id) => db.find(id)).filter(Boolean).map((d) => db.cardOf(d!));
    else if (b.titleId && db.find(b.titleId)) items = [db.cardOf(db.find(b.titleId)!)];
    if (!items.length) return err(400, 'Nothing to play');
    if (b.shuffle) items = items.slice().sort(() => Math.random() - 0.5);
    const id = `q${++seq}`;
    queues.set(id, { items, index: 0, shuffle: !!b.shuffle });
    return ok(queueView(id));
  }
  if ((m = /^\/queues\/([^/]+)(?:\/(next|previous|position))?$/.exec(path))) {
    const queue = queues.get(m[1]);
    if (!queue) return err(404, 'Queue not found');
    const step = () => ({ index: queue.index, count: queue.items.length, item: queue.items[queue.index] ?? null });
    if (method === 'GET' && !m[2]) return ok(queueView(m[1]));
    if (method === 'POST' && m[2] === 'next') {
      queue.index = Math.min(queue.items.length, queue.index + 1);
      return ok(step());
    }
    if (method === 'POST' && m[2] === 'previous') {
      queue.index = Math.max(0, queue.index - 1);
      return ok(step());
    }
    if (method === 'PUT' && m[2] === 'position') {
      queue.index = Math.max(0, Math.min(queue.items.length, Number(b.index) || 0));
      return ok(step());
    }
  }

  if (path.startsWith('/admin/collections') || path === '/admin/badges') {
    if (method === 'GET' && path === '/admin/collections') return ok({ collections: sorted().map(adminView), sorts: ['added', 'title', 'year', 'year-asc', 'rating', 'random'] });
    if (method === 'POST' && path === '/admin/collections/preview') {
      try {
        const items = b.kind === 'manual' ? itemsOf({ id: '', name: '', description: null, kind: 'manual', rules: {}, pinned: false, pos: 0, titleIds: (b.titleIds ?? []) as string[] }) : matches((b.rules ?? {}) as CollectionRules);
        return ok({ count: items.length, items: items.slice(0, 24) });
      } catch (e) {
        return err(400, e instanceof Error ? e.message : 'Invalid rules');
      }
    }
    if (method === 'POST' && path === '/admin/collections/sync-tmdb') return ok({ created: 0, existing: 0 });
    if (method === 'PUT' && path === '/admin/collections/order') {
      ((b.ids ?? []) as string[]).forEach((id, i) => {
        const c = colls.find((x) => x.id === id);
        if (c) c.pos = i;
      });
      return ok();
    }
    if (method === 'POST' && path === '/admin/collections') {
      if (!String(b.name ?? '').trim()) return err(400, 'A collection needs a name');
      const c: Coll = { id: String(++seq), name: String(b.name).trim(), description: b.description ?? null, kind: b.kind ?? 'smart', rules: b.rules ?? {}, pinned: !!b.pinned, pos: colls.length, titleIds: b.titleIds ?? [] };
      colls.push(c);
      return { status: 201, body: adminView(c) };
    }
    if ((m = /^\/admin\/collections\/([^/]+)$/.exec(path))) {
      const c = colls.find((x) => x.id === m![1]);
      if (!c) return err(404, 'Collection not found');
      if (method === 'DELETE') {
        colls.splice(colls.indexOf(c), 1);
        return ok();
      }
      if (method === 'PUT') {
        Object.assign(c, { name: String(b.name ?? c.name).trim(), description: b.description ?? null, rules: b.rules ?? c.rules, pinned: !!b.pinned, titleIds: b.titleIds ?? c.titleIds });
        return ok(adminView(c));
      }
    }
    if (path === '/admin/badges') {
      if (method === 'GET') return ok({ config: badgeConfig, defaults: badgeDefaults });
      if (method === 'PUT') {
        badgeConfig = b as BadgeConfig;
        return ok(badgeConfig);
      }
    }
  }
  return null;
}
