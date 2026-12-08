import { describe, expect, it } from 'vitest';
import { fmtCap, primaryAddress, probePublicUrl } from './remote';

const reply = (body: unknown, status = 200) => async () => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const n = { nonce: 'abc123', url: 'https://tv.example.org/api/v1/health?nonce=abc123' };

describe('browser reachability probe', () => {
  it('succeeds when the nonce comes back', async () => {
    const p = await probePublicUrl(n, reply({ ok: true, nonce: 'abc123' }) as typeof fetch);
    expect(p.ok).toBe(true);
    expect(p.status).toBe(200);
  });

  it('asks for the issued URL without cookies or caching', async () => {
    let seen: { url: string; init?: RequestInit } | null = null;
    await probePublicUrl(n, (async (url: string, init?: RequestInit) => {
      seen = { url, init };
      return new Response(JSON.stringify({ ok: true, nonce: 'abc123' }));
    }) as unknown as typeof fetch);
    expect(seen!.url).toBe(n.url);
    expect(seen!.init).toMatchObject({ cache: 'no-store', credentials: 'omit' });
  });

  it('fails on a wrong nonce (another server, or a cache)', async () => {
    const p = await probePublicUrl(n, reply({ ok: true, nonce: 'other' }) as typeof fetch);
    expect(p.ok).toBe(false);
    expect(p.error).toMatch(/nonce/);
    expect((await probePublicUrl(n, reply({ ok: true, nonce: null }) as typeof fetch)).ok).toBe(false);
  });

  it('fails on something that is not Tachyon', async () => {
    expect((await probePublicUrl(n, (async () => new Response('<html>router</html>')) as typeof fetch)).error).toMatch(/not from Tachyon/);
    expect((await probePublicUrl(n, reply({}, 502) as typeof fetch)).error).toMatch(/502/);
  });

  it('reports a network error and a timeout', async () => {
    const down = (async () => { throw new TypeError('Failed to fetch'); }) as typeof fetch;
    expect((await probePublicUrl(n, down)).error).toBe('Failed to fetch');
    const hang = ((_u: string, init?: RequestInit) => new Promise((_r, rej) => init?.signal?.addEventListener('abort', () => rej(new DOMException('Aborted', 'AbortError'))))) as unknown as typeof fetch;
    const p = await probePublicUrl(n, hang, 20);
    expect(p.ok).toBe(false);
    expect(p.error).toMatch(/no answer/);
  });
});

describe('formatting', () => {
  it('words the cap', () => {
    expect(fmtCap(0)).toBe('No cap');
    expect(fmtCap(800)).toBe('800 kbps');
    expect(fmtCap(4000)).toBe('4 Mbps');
    expect(fmtCap(2500)).toBe('2.5 Mbps');
  });
  it('picks the address people use', () => {
    expect(primaryAddress({ publicUrl: 'https://x.org', lanUrls: ['http://192.168.1.2:8790'] })).toBe('https://x.org');
    expect(primaryAddress({ publicUrl: null, lanUrls: ['http://192.168.1.2:8790'] })).toBe('http://192.168.1.2:8790');
    expect(primaryAddress({ publicUrl: null, lanUrls: [] })).toBeNull();
  });
});
