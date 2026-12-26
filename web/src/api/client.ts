import type { Page } from './types';
import { readStore } from '../lib/storage';

export const TOKEN_KEY = 'tachyon.token';
export const PROFILE_KEY = 'tachyon.profile';
/** An admin's "Show hidden languages" switch: ask the server to include titles hidden for their language. */
export const SHOW_HIDDEN_KEY = 'tachyon.showHiddenLanguages';
export const API_BASE = '/api/v1';

export class ApiError extends Error {
  status: number;
  code: string;
  /** Machine-readable details the server sent with the error (`error.data`). */
  data?: unknown;
  constructor(status: number, code: string, message: string, data?: unknown) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.data = data;
  }
}

type UnauthorizedHandler = () => void;
let onUnauthorized: UnauthorizedHandler | null = null;
export function setUnauthorizedHandler(fn: UnauthorizedHandler | null): void {
  onUnauthorized = fn;
}

export function getToken(): string | null {
  return readStore(TOKEN_KEY);
}

type Params = Record<string, string | number | boolean | null | undefined>;

export function buildUrl(path: string, params?: Params): string {
  const base = path.startsWith('/') ? API_BASE + path : `${API_BASE}/${path}`;
  if (!params) return base;
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v === null || v === undefined || v === '') continue;
    q.set(k, String(v));
  }
  const s = q.toString();
  return s ? `${base}?${s}` : base;
}

function headers(extra?: HeadersInit): Headers {
  const h = new Headers(extra);
  const token = getToken();
  if (token) h.set('Authorization', `Bearer ${token}`);
  const profile = readStore(PROFILE_KEY);
  if (profile) h.set('X-Tachyon-Profile', profile);
  if (readStore(SHOW_HIDDEN_KEY) === '1') h.set('X-Tachyon-Show-Hidden', '1');
  // the time zone, so recommendations know what time of day it is here
  h.set('X-Tachyon-Tz-Offset', String(-new Date().getTimezoneOffset()));
  return h;
}

async function parseError(res: Response): Promise<ApiError> {
  let code = `http_${res.status}`;
  let message = res.statusText || 'Request failed';
  let data: unknown;
  try {
    const body = (await res.json()) as { error?: { code?: string; message?: string; data?: unknown } };
    if (body.error) {
      code = body.error.code ?? code;
      message = body.error.message ?? message;
      data = body.error.data;
    }
  } catch {
    /* non-JSON error body */
  }
  return new ApiError(res.status, code, message, data);
}

async function request<T>(method: string, path: string, opts: { params?: Params; body?: unknown; signal?: AbortSignal; keepalive?: boolean } = {}): Promise<T> {
  const h = headers(opts.body !== undefined ? { 'Content-Type': 'application/json' } : undefined);
  h.set('X-Tachyon-Client', 'Tachyon Web');
  const res = await fetch(buildUrl(path, opts.params), {
    method,
    headers: h,
    body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
    signal: opts.signal,
    keepalive: opts.keepalive,
  });
  if (!res.ok) {
    const err = await parseError(res);
    if (err.status === 401 && onUnauthorized && !path.startsWith('/auth/')) onUnauthorized();
    throw err;
  }
  if (res.status === 204) return undefined as T;
  const text = await res.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

/** A plain `fetch` that carries the sign-in (for answers that are not JSON, like the connection test's download). */
export function authFetch(path: string, params?: Params, signal?: AbortSignal): Promise<Response> {
  return fetch(buildUrl(path, params), { headers: headers({ 'X-Tachyon-Client': 'Tachyon Web' }), signal, cache: 'no-store' });
}

export const api = {
  get: <T>(path: string, params?: Params, signal?: AbortSignal) => request<T>('GET', path, { params, signal }),
  post: <T = void>(path: string, body?: unknown, opts?: { keepalive?: boolean }) => request<T>('POST', path, { body: body ?? {}, keepalive: opts?.keepalive }),
  put: <T = void>(path: string, body: unknown) => request<T>('PUT', path, { body }),
  patch: <T = void>(path: string, body: unknown) => request<T>('PATCH', path, { body }),
  del: <T = void>(path: string, body?: unknown) => request<T>('DELETE', path, body === undefined ? {} : { body }),
  /** A multipart upload (the browser sets the boundary, so no content type here). */
  upload: async <T = void>(path: string, form: FormData) => {
    const res = await fetch(buildUrl(path), { method: 'POST', headers: headers({ 'X-Tachyon-Client': 'Tachyon Web' }), body: form });
    if (!res.ok) throw await parseError(res);
    const text = await res.text();
    return (text ? JSON.parse(text) : undefined) as T;
  },
  /** POST a plain text body (a config file). */
  postText: async <T = void>(path: string, text: string) => {
    const res = await fetch(buildUrl(path), { method: 'POST', headers: headers({ 'Content-Type': 'text/plain', 'X-Tachyon-Client': 'Tachyon Web' }), body: text });
    if (!res.ok) throw await parseError(res);
    const t = await res.text();
    return (t ? JSON.parse(t) : undefined) as T;
  },
  /** One page of a cursor-paged list. */
  page: <T>(path: string, opts: { cursor?: string | null; limit?: number; params?: Params; signal?: AbortSignal } = {}) =>
    request<Page<T>>('GET', path, {
      params: { ...opts.params, limit: opts.limit, cursor: opts.cursor ?? undefined },
      signal: opts.signal,
    }),
};

/** Follow nextCursor until exhausted (or maxPages) and return every item. */
export async function collectPages<T>(path: string, opts: { limit?: number; params?: Params; maxPages?: number } = {}): Promise<T[]> {
  const out: T[] = [];
  let cursor: string | null = null;
  for (let i = 0; i < (opts.maxPages ?? 50); i++) {
    const page: Page<T> = await api.page<T>(path, { cursor, limit: opts.limit, params: opts.params });
    out.push(...page.items);
    if (!page.nextCursor) break;
    cursor = page.nextCursor;
  }
  return out;
}

/** Lets the mock API stand in for media bytes the dev server doesn't have (see mock/media.ts). */
let mediaOverride: ((url: string) => string | null) | null = null;
export function setMediaOverride(fn: ((url: string) => string | null) | null): void {
  mediaOverride = fn;
}

/** Endpoints whose image can be asked for at a given width. */
const SIZED = /\/art\/|\/photos\/[^/]+\/(thumb|image)$|\/books\/[^/]+\/pages\/\d+$/;

/** Image/media URLs can't send headers, so the token rides on the query string. */
export function mediaUrl(url: string | null, width?: number): string | null {
  if (!url) return null;
  const faked = mediaOverride?.(url);
  if (faked) return faked;
  if (!url.startsWith('/') && !url.startsWith(window.location.origin)) return url;
  try {
    const u = new URL(url, window.location.origin);
    if (width && SIZED.test(u.pathname) && !u.searchParams.has('w')) u.searchParams.set('w', String(width));
    const token = getToken();
    if (token && !u.searchParams.has('token')) u.searchParams.set('token', token);
    return u.pathname + u.search;
  } catch {
    return url;
  }
}
