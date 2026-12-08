import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api, ApiError, buildUrl, collectPages } from './client';

const ok = (body: unknown) => new Response(JSON.stringify(body), { status: 200 });

describe('api client', () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => vi.unstubAllGlobals());

  it('builds urls and skips empty params', () => {
    expect(buildUrl('/home')).toBe('/api/v1/home');
    expect(buildUrl('/libraries/a/titles', { filter: 'all', sort: undefined, cursor: null, limit: 60 })).toBe('/api/v1/libraries/a/titles?filter=all&limit=60');
  });

  it('sends bearer token and profile headers', async () => {
    localStorage.setItem('tachyon.token', 'tok');
    localStorage.setItem('tachyon.profile', 'p2');
    const f = vi.fn().mockResolvedValue(ok({ ok: true }));
    vi.stubGlobal('fetch', f);
    await api.get('/status');
    const h = f.mock.calls[0][1].headers as Headers;
    expect(h.get('Authorization')).toBe('Bearer tok');
    expect(h.get('X-Tachyon-Profile')).toBe('p2');
  });

  it('follows nextCursor until null', async () => {
    const pages = [
      { items: [1, 2], nextCursor: 'a' },
      { items: [3], nextCursor: 'b' },
      { items: [4], nextCursor: null },
    ];
    const f = vi.fn().mockImplementation(() => Promise.resolve(ok(pages.shift())));
    vi.stubGlobal('fetch', f);
    const all = await collectPages<number>('/libraries/x/titles', { limit: 2, params: { filter: 'all' } });
    expect(all).toEqual([1, 2, 3, 4]);
    expect(f.mock.calls.map((c) => c[0])).toEqual([
      '/api/v1/libraries/x/titles?filter=all&limit=2',
      '/api/v1/libraries/x/titles?filter=all&limit=2&cursor=a',
      '/api/v1/libraries/x/titles?filter=all&limit=2&cursor=b',
    ]);
  });

  it('parses error bodies and handles 204', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(new Response(JSON.stringify({ error: { code: 'not_found', message: 'nope' } }), { status: 404 })).mockResolvedValueOnce(new Response(null, { status: 204 })));
    await expect(api.get('/titles/x')).rejects.toMatchObject({ status: 404, code: 'not_found', message: 'nope' });
    await expect(api.post('/titles/x/watched')).resolves.toBeUndefined();
    expect(new ApiError(500, 'x', 'y').name).toBe('ApiError');
  });
});
