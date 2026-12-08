import * as db from './data';
import type { PlayRequest } from '../api/types';
import { API_BASE } from '../api/client';
import { handleAdmin, mockHealth } from './admin';
import { handleDownloads } from './downloads';
import { handleEdit } from './edit';
import { aiSubtitleResponse, handleAi } from './ai';
import { handleLists, homeRows } from './lists';
import { handleLiveTv, handleLiveTvAdmin } from './livetv';
import { extrasFor, handlePeople } from './people';
import { handleMedia, installMediaOverride } from './media';
import { handleRequests } from './requests';
import { handleSubtitles } from './subtitles';
import { handleTrakt } from './trakt';

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}
const empty = () => new Response(null, { status: 204 });
const notFound = (what: string) => json({ error: { code: 'not_found', message: `${what} not found` } }, 404);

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
  const trakt = handleTrakt(method, path, q, body);
  if (trakt) return trakt;
  const subs = handleSubtitles(method, path, q, body);
  if (subs) return subs;
  // `?firstrun` in the page address shows the first-run wizard.
  if (method === 'GET' && path === '/auth/setup') return json({ needed: new URLSearchParams(window.location.search).has('firstrun') });
  if (method === 'GET' && path === '/health') return json(mockHealth(q.get('nonce')));
  if (method === 'POST' && path === '/auth/profile') {
    const b = (body ?? {}) as { profileId?: string; pin?: string };
    // mock PIN for the 'Joe' profile is 1234
    if (b.profileId === 'p1' && b.pin !== '1234') return json({ error: { code: 'forbidden', message: 'wrong PIN' } }, 403);
    return json({
      token: 'mock-token',
      user: { id: 'u1', name: 'joe', admin: true },
      profiles: [
        { id: 'p1', name: 'Joe', color: '#7C9CFF', hasPin: true },
        { id: 'p2', name: 'Family', color: '#F0B35A' },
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
        { id: 'p2', name: 'Family', color: '#F0B35A' },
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
  const tvAdmin = handleLiveTvAdmin(method, path, body);
  if (tvAdmin) return tvAdmin.body === undefined ? new Response(null, { status: tvAdmin.status }) : json(tvAdmin.body, tvAdmin.status);
  const editReply = handleEdit(method, path, q, body);
  if (editReply) return editReply.body === undefined ? new Response(null, { status: editReply.status }) : json(editReply.body, editReply.status);
  const adminReply = handleAdmin(method, path, q, body);
  if (adminReply) return adminReply.body === undefined ? new Response(null, { status: adminReply.status }) : json(adminReply.body, adminReply.status);
  const peopleReply = handlePeople(method, path);
  if (peopleReply) return json(peopleReply.body, peopleReply.status);
  const media = handleMedia(method, path, q, body);
  if (media) {
    if (media instanceof Response) return media;
    return media.body === undefined ? new Response(null, { status: media.status }) : json(media.body, media.status);
  }
  if (method === 'GET' && path === '/home') {
    const h = db.home();
    h.rows.splice(1, 0, ...homeRows());
    return json(h);
  }
  if (method === 'GET' && path === '/libraries') return json(db.LIBRARIES);
  if (method === 'GET' && path === '/status') return json(db.STATUS);
  if (method === 'GET' && path === '/search') return json({ items: db.search(q.get('q') ?? '') });

  if (method === 'GET' && (m = /^\/libraries\/([^/]+)\/titles$/.exec(path))) {
    if (!db.LIBRARIES.some((l) => l.id === m![1])) return notFound('Library');
    const limit = Math.min(200, Math.max(1, Number(q.get('limit')) || 60));
    return json(db.titles(m[1], q.get('filter') || 'all', q.get('sort') || 'added', limit, q.get('cursor')));
  }
  if (method === 'GET' && (m = /^\/titles\/([^/]+)\/children$/.exec(path))) {
    const season = db.parseSeason(m[1]);
    if (season) return json(db.episodesOf(season.def, season.s));
    const def = db.find(m[1]);
    if (!def) return notFound('Title');
    if (def.kind === 'movie') return json([]);
    return json(def.absolute ? db.episodesOf(def, 1) : db.seasonCards(def));
  }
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
        body = undefined;
      }
    }
    const hdr = new Headers(init?.headers);
    const delay = /^\/progress|\/stop/.test(url.pathname) || url.pathname.includes('/sessions/') ? 10 : 120 + Math.random() * 140;
    await wait(delay, init?.signal ?? undefined);
    if (!url.pathname.startsWith(`${API_BASE}/auth/`) && url.pathname !== `${API_BASE}/health` && !hdr.get('Authorization')) {
      return json({ error: { code: 'unauthorized', message: 'Sign in required' } }, 401);
    }
    return handle(method, url, body);
  };
  installMediaOverride();
  console.info('[tachyon] mock API enabled (VITE_MOCK=1)');
}
