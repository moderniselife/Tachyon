import { afterEach, describe, expect, it, vi } from 'vitest';
import { probeServer, serverState } from './serverUp';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const answer = (status: number) => vi.fn(async () => new Response('', { status }));

describe('server state', () => {
  it('an answer from Tachyon is up', async () => {
    vi.stubGlobal('fetch', answer(200));
    expect(await probeServer()).toBe('up');
  });
  it('a proxy 502/503/504 is down (a restart)', async () => {
    for (const code of [502, 503, 504]) {
      vi.stubGlobal('fetch', answer(code));
      expect(await probeServer()).toBe('down');
    }
  });
  it('a refused connection is down', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('Failed to fetch'); }));
    expect(await probeServer()).toBe('down');
  });
  it('no answer in time is slow, not down', async () => {
    vi.stubGlobal('fetch', vi.fn((_u: string, init: RequestInit) => new Promise((_res, rej) => {
      init.signal?.addEventListener('abort', () => rej(new DOMException('aborted', 'AbortError')));
    })));
    expect(await probeServer(20)).toBe('slow');
  });
  it('one refusal followed by an answer is up', async () => {
    const f = vi.fn().mockRejectedValueOnce(new TypeError('x')).mockResolvedValue(new Response('', { status: 200 }));
    vi.stubGlobal('fetch', f);
    expect(await serverState(1000, 1)).toBe('up');
  });
  it('two refusals in a row are down', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('x'); }));
    expect(await serverState(1000, 1)).toBe('down');
  });
});
