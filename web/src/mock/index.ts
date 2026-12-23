import { mockCharts } from './charts';

let mockDefault: string | null = (() => { try { return sessionStorage.getItem('mock.defaultProfile'); } catch { return null; } })();
const mockWanted: { mediaType: 'movie' | 'tv'; tmdbId: number; title: string; year: number | null; poster: string | null; createdAt: string }[] = [
  { mediaType: 'movie', tmdbId: 1107, title: 'Charge', year: 2024, poster: '/mock-art/charge-poster.webp', createdAt: '2026-12-14T09:00:00Z' },
];
import * as db from './data';
import type { PlayRequest } from '../api/types';
import { API_BASE } from '../api/client';
import { handleAdmin, mockHealth } from './admin';
import { handleDownloads } from './downloads';
import { handleEdit } from './edit';
import { aiSubtitleResponse, handleAi } from './ai';
import { handleLists, homeRows } from './lists';
import { handleChannelsAdmin } from './channels';
import { handleLiveTv, handleLiveTvAdmin } from './livetv';
import { extrasFor, handlePeople } from './people';
import { handleMedia, installMediaOverride } from './media';
import { handleCourses } from './courses';
import { handleRequests } from './requests';
import { handleTmdb } from './tmdb';
import { handleSubtitles } from './subtitles';
import { handleTrakt } from './trakt';
import { handleHistoryImport } from './historyImport';
import { handleCategories, homeExtras } from './categories';
import { handleTaste } from './taste';

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}
const empty = () => new Response(null, { status: 204 });
const notFound = (what: string) => json({ error: { code: 'not_found', message: `${what} not found` } }, 404);

// `?mocklibs=30` (remembered for the tab) pads the library list so the navigation can be tried with many.
const mockKinds = ['movies', 'shows', 'anime', 'music', 'photos', 'books'] as const;
const mockWords = ['Action', 'Family', 'Classics', 'Documentary', 'Kids', 'Foreign', 'Comedy', 'Horror', 'Concerts', 'Archive'];
function mockLibraries() {
  let n = 0;
  try {
    const fromUrl = new URLSearchParams(window.location.search).get('mocklibs');
    if (fromUrl) window.sessionStorage.setItem('tachyon.mocklibs', fromUrl);
    n = Math.min(60, Number(window.sessionStorage.getItem('tachyon.mocklibs')) || 0);
  } catch { /* no storage */ }
  const base = db.LIBRARIES.filter((l) => l.kind !== 'live');
  if (n <= base.length) return db.LIBRARIES;
  const extra = Array.from({ length: n - base.length }, (_, i) => {
    const kind = mockKinds[i % mockKinds.length];
    const count = 40 + ((i * 7919) % 9000);
    return { id: `mock-lib-${i}`, name: `${mockWords[i % mockWords.length]} ${kind === 'movies' ? 'movies' : kind === 'shows' ? 'shows' : kind} ${Math.floor(i / mockWords.length) + 1}`, kind, count, countLabel: count.toLocaleString('en-US') };
  });
  return [...base, ...extra, ...db.LIBRARIES.filter((l) => l.kind === 'live')];
}

const wait = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    const t = setTimeout(resolve, ms);
    signal?.addEventListener('abort', () => {
      clearTimeout(t);
      reject(new DOMException('Aborted', 'AbortError'));
    });
  });

export async function handle(method: string, url: URL, body: unknown): Promise<Response> {
  const path = url.pathname.slice(API_BASE.length) || '/';
  const q = url.searchParams;
  let m: RegExpExecArray | null;

  const req = handleRequests(method, path, q, body);
  if (req) return req;
  const dl = handleDownloads(method, path, body);
  if (dl) return dl;
  const tmdb = handleTmdb(method, path);
  if (tmdb) return json(tmdb.body, tmdb.status);
  const trakt = handleTrakt(method, path, q, body);
  if (trakt) return trakt;
  const cats = handleCategories(method, path, q);
  if (cats) return cats;
  const history = handleHistoryImport(method, path, body);
  if (history) return history;
  const subs = handleSubtitles(method, path, q, body);
  if (subs) return subs;
  const taste = handleTaste(method, path, q, body);
  if (taste) return taste;
  // `?firstrun` in the page address shows the first-run wizard.
  if (method === 'GET' && path === '/auth/setup') return json({ needed: new URLSearchParams(window.location.search).has('firstrun') });
  if (method === 'GET' && path === '/health') return json(mockHealth(q.get('nonce')));
  if (method === 'POST' && path === '/auth/profile') {
    const b = (body ?? {}) as { profileId?: string; pin?: string };
    // mock PIN for the 'Joe' profile is 1234
    if (b.profileId === 'p1' && b.pin !== '1234') return json({ error: { code: 'wrong_pin', message: 'wrong PIN' } }, 403);
    return json({
      token: 'mock-token',
      user: { id: 'u1', name: 'joe', admin: true },
      profiles: [
        { id: 'p1', name: 'Joe', color: '#7C9CFF', hasPin: true },
        { id: 'p2', name: 'Family', color: '#F0B35A', isDefault: mockDefault === 'p2' },
        { id: 'p3', name: 'Kids', color: '#5EEAD4', maxRating: 'PG' },
      ],
    });
  }
  if (method === 'POST' && (path === '/auth/login' || path === '/auth/setup')) {
    const b = (body ?? {}) as { username?: string; password?: string };
    if (!b.username || !b.password) return json({ error: { code: 'bad_request', message: 'Username and password are required' } }, 400);
    return json({
      token: 'mock-token',
      user: { id: 'u1', name: b.username, admin: true },
      profiles: [
        { id: 'p1', name: 'Joe', color: '#7C9CFF', hasPin: true },
        { id: 'p2', name: 'Family', color: '#F0B35A', isDefault: mockDefault === 'p2' },
        { id: 'p3', name: 'Kids', color: '#5EEAD4', maxRating: 'PG' },
      ],
    });
  }
  if (method === 'GET' && /^\/auth\/invite\/[^/]+$/.test(path)) return json({ valid: true, serverName: 'Tachyon' });
  const sub = method === 'GET' ? aiSubtitleResponse(path) : null;
  if (sub) return sub;
  const aiReply = handleAi(method, path, q, body);
  if (aiReply) return aiReply.body === undefined ? new Response(null, { status: aiReply.status }) : json(aiReply.body, aiReply.status);
  const listReply = handleLists(method, path, q, body);
  if (listReply) return listReply.body === undefined ? new Response(null, { status: listReply.status }) : json(listReply.body, listReply.status);
  const tvReply = handleLiveTv(method, path, q, body);
  if (tvReply) return tvReply.body === undefined ? new Response(null, { status: tvReply.status }) : json(tvReply.body, tvReply.status);
  const chAdmin = handleChannelsAdmin(method, path, q, body);
  if (chAdmin) return chAdmin.body === undefined ? new Response(null, { status: chAdmin.status }) : json(chAdmin.body, chAdmin.status);
  const tvAdmin = handleLiveTvAdmin(method, path, body);
  if (tvAdmin) return tvAdmin.body === undefined ? new Response(null, { status: tvAdmin.status }) : json(tvAdmin.body, tvAdmin.status);
  const editReply = handleEdit(method, path, q, body);
  if (editReply) return editReply.body === undefined ? new Response(null, { status: editReply.status }) : json(editReply.body, editReply.status);
  const adminReply = handleAdmin(method, path, q, body);
  if (adminReply) return adminReply.body === undefined ? new Response(null, { status: adminReply.status }) : json(adminReply.body, adminReply.status);
  const peopleReply = handlePeople(method, path);
  if (peopleReply) return json(peopleReply.body, peopleReply.status);
  const coursesReply = handleCourses(method, path, q, body);
  if (coursesReply) return coursesReply.body === undefined ? new Response(null, { status: coursesReply.status }) : json(coursesReply.body, coursesReply.status);
  const media = handleMedia(method, path, q, body);
  if (media) {
    if (media instanceof Response) return media;
    return media.body === undefined ? new Response(null, { status: media.status }) : json(media.body, media.status);
  }
  if (method === 'GET' && path === '/home') {
    const h = db.home();
    h.rows.splice(1, 0, ...homeRows());
    const x = homeExtras(h.rows);
    h.rows.splice(x.at, 0, ...(x.rows as typeof h.rows));
    return json({ ...h, charts: mockCharts(null).charts, about: x.about, moods: x.moods, band: x.band });
  }
  if (method === 'GET' && path === '/charts') return json(mockCharts(q.get('region')));
  if (method === 'PUT' && (m = /^\/profiles\/([^/]+)\/default$/.exec(path))) {
    const on = !!(body as { default?: boolean } | undefined)?.default;
    mockDefault = on ? m[1] : mockDefault === m[1] ? null : mockDefault;
    const profiles = [{ id: 'p1', name: 'Joe', color: '#7C9CFF', hasPin: true }, { id: 'p2', name: 'Family', color: '#F0B35A' }, { id: 'p3', name: 'Kids', color: '#5EEAD4', maxRating: 'PG' }].map((p) => ({ ...p, isDefault: p.id === mockDefault }));
    return json({ token: 'mock-token', user: { id: 'u1', name: 'joe', admin: true }, profiles });
  }
  if (method === 'GET' && path === '/auth/me') {
    const profiles = [{ id: 'p1', name: 'Joe', color: '#7C9CFF' }, { id: 'p2', name: 'Family', color: '#F0B35A' }, { id: 'p3', name: 'Kids', color: '#5EEAD4', maxRating: 'PG' }].map((p) => ({ ...p, isDefault: p.id === mockDefault }));
    return json({ token: 'mock-token', user: { id: 'u1', name: 'joe', admin: true }, profiles });
  }
  if (method === 'GET' && path === '/wanted') return json({ items: mockWanted });
  if ((m = /^\/wanted\/(movie|tv)\/(\d+)$/.exec(path))) {
    const [mt, id] = [m[1] as 'movie' | 'tv', Number(m[2])];
    const i = mockWanted.findIndex((w) => w.mediaType === mt && w.tmdbId === id);
    if (method === 'DELETE') {
      if (i >= 0) mockWanted.splice(i, 1);
      return new Response(null, { status: 204 });
    }
    if (method === 'PUT') {
      const b = (body ?? {}) as { title?: string; year?: number; poster?: string };
      if (i < 0) mockWanted.unshift({ mediaType: mt, tmdbId: id, title: b.title ?? 'Something', year: b.year ?? null, poster: b.poster ?? null, createdAt: new Date().toISOString() });
      return json({ wanted: true });
    }
  }
  if (method === 'GET' && path === '/libraries') return json(mockLibraries());
  if (method === 'GET' && path === '/status') return json(db.STATUS);
  if (method === 'GET' && path === '/search') return json({ items: db.search(q.get('q') ?? '') });

  if (method === 'GET' && (m = /^\/libraries\/([^/]+)\/titles$/.exec(path))) {
    const libId = m[1].startsWith('mock-lib-') ? db.LIBRARIES.find((l) => l.kind === mockKinds[Number(m![1].split('-')[2]) % mockKinds.length])?.id ?? m[1] : m[1];
    if (!db.LIBRARIES.some((l) => l.id === libId)) return notFound('Library');
    const limit = Math.min(200, Math.max(1, Number(q.get('limit')) || 60));
    return json(db.titles(libId, q.get('filter') || 'all', q.get('sort') || 'added', limit, q.get('cursor')));
  }
  if (method === 'GET' && (m = /^\/titles\/([^/]+)\/children$/.exec(path))) {
    const season = db.parseSeason(m[1]);
    if (season) return json(db.episodesOf(season.def, season.s));
    const def = db.find(m[1]);
    if (!def) return notFound('Title');
    if (def.kind === 'movie') return json([]);
    return json(def.absolute ? db.episodesOf(def, 1) : db.seasonCards(def));
  }
  if ((m = /^\/parties(?:\/([A-Za-z0-9-]+))?(?:\/(beat|control|leave))?$/.exec(path))) {
    const now = Date.now();
    const st = (globalThis as unknown as { __party?: Record<string, unknown> }).__party;
    if (method === 'POST' && !m[1]) {
      const b = (body ?? {}) as { titleId?: string; positionMs?: number; playing?: boolean };
      const p = { code: 'K7MQ2X', titleId: b.titleId ?? '1', title: 'Arrival', showTitle: null, playing: !!b.playing, positionMs: b.positionMs ?? 0, rate: 1, version: 1, changedBy: 'Joe', updatedAt: now, host: true,
        members: [{ name: 'Joe', host: true, you: true, positionMs: 0, buffering: false }, { name: 'Scott', host: false, you: false, positionMs: 0, buffering: false }] };
      (globalThis as unknown as { __party?: unknown }).__party = p;
      return json({ ...p, positionNowMs: p.positionMs, serverNow: now }, 201);
    }
    if (!st) return notFound('Watch party');
    if (m[2] === 'leave') { (globalThis as unknown as { __party?: unknown }).__party = undefined; return empty(); }
    if (m[2] === 'control') {
      const b = (body ?? {}) as { positionMs?: number; playing?: boolean; titleId?: string };
      Object.assign(st, { playing: !!b.playing, positionMs: b.positionMs ?? 0, version: (st.version as number) + 1, updatedAt: now, titleId: b.titleId ?? st.titleId });
    }
    const pos = (st.positionMs as number) + (st.playing ? now - (st.updatedAt as number) : 0);
    return json({ ...st, positionNowMs: pos, serverNow: now });
  }
  if (method === 'GET' && /^\/titles\/[^/]+\/trailer$/.test(path)) return json({ key: 'dQw4w9WgXcQ', name: 'Official Trailer', type: 'Trailer' });
  if (method === 'GET' && (m = /^\/titles\/([^/]+)\/next$/.exec(path))) {
    const def = db.find(m[1]);
    return def ? json(db.detail(def).next) : notFound('Title');
  }
  if (method === 'GET' && (m = /^\/titles\/([^/]+)$/.exec(path))) {
    const def = db.find(m[1]);
    return def ? json({ ...db.detail(def), ...extrasFor(def) }) : notFound('Title');
  }
  if (method === 'POST' && (m = /^\/titles\/([^/]+)\/play$/.exec(path))) {
    const s = db.play(m[1], (body ?? undefined) as PlayRequest | undefined);
    return s ? json(s) : notFound('Title');
  }
  if (method === 'POST' && (m = /^\/titles\/([^/]+)\/watched$/.exec(path))) return db.setWatched(m[1], true) ? empty() : notFound('Title');
  if (method === 'DELETE' && (m = /^\/titles\/([^/]+)\/watched$/.exec(path))) return db.setWatched(m[1], false) ? empty() : notFound('Title');
  if (method === 'POST' && (m = /^\/sessions\/([^/]+)\/(progress|stop)$/.exec(path))) {
    const b = (body ?? {}) as { positionMs?: number };
    return db.recordProgress(m[1], b.positionMs ?? 0) ? empty() : notFound('Session');
  }
  return json({ error: { code: 'not_found', message: `No mock route for ${method} ${path}` } }, 404);
}

/** Replace window.fetch so /api/v1 requests are answered locally. */
export function installMockApi(): void {
  const real = window.fetch.bind(window);
  // ?slowplay=<ms>: starting playback takes that long, like a slow remote source opening a file.
  const slowPlay = Number(new URLSearchParams(window.location.search).get('slowplay')) || 0;
  window.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
    const req = input instanceof Request ? input : null;
    const raw = req ? req.url : String(input);
    const url = new URL(raw, window.location.origin);
    if (url.origin !== window.location.origin || !url.pathname.startsWith(API_BASE)) return real(input, init);
    const method = (init?.method ?? req?.method ?? 'GET').toUpperCase();
    let body: unknown;
    const rawBody = init?.body;
    if (typeof rawBody === 'string') {
      try {
        body = JSON.parse(rawBody);
      } catch {
        body = rawBody; // a text body (a config file)
      }
    }
    const hdr = new Headers(init?.headers);
    const delay = slowPlay && method === 'POST' && url.pathname.endsWith('/play') ? slowPlay
      : /^\/progress|\/stop/.test(url.pathname) || url.pathname.includes('/sessions/') ? 10 : 120 + Math.random() * 140;
    await wait(delay, init?.signal ?? undefined);
    if (!url.pathname.startsWith(`${API_BASE}/auth/`) && url.pathname !== `${API_BASE}/health` && !hdr.get('Authorization')) {
      return json({ error: { code: 'unauthorized', message: 'Sign in required' } }, 401);
    }
    return handle(method, url, body);
  };
  installMediaOverride();
  console.info('[tachyon] mock API enabled (VITE_MOCK=1)');
}
