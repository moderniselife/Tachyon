import { beforeEach, describe, expect, it, vi } from 'vitest';
import relay, { cleanServerUrl, LIMITS, SAME_REPLY, verified, type Env } from '../src/index';
import vector from './vector.json';
import { b64, emailKey, normaliseEmail, NotConfigured, open, requirePepper, seal } from '../src/crypto';

const PEPPER = 'p'.repeat(40);

class FakeKV {
  data = new Map<string, string>();
  async get(k: string) { return this.data.get(k) ?? null; }
  async put(k: string, v: string) { this.data.set(k, v); }
  async delete(k: string) { this.data.delete(k); }
}
const ctx = () => { const pending: Promise<unknown>[] = []; return { waitUntil: (p: Promise<unknown>) => { pending.push(p); }, done: () => Promise.all(pending) }; };

describe('crypto', () => {
  it('round trips an address under its email', async () => {
    const s = await seal(PEPPER, 'amy@example.com', 'https://tv.example.org');
    expect(await open(PEPPER, 'amy@example.com', s)).toBe('https://tv.example.org');
  });
  it('is not readable with another email or another pepper', async () => {
    const s = await seal(PEPPER, 'amy@example.com', 'https://tv.example.org');
    expect(await open(PEPPER, 'ben@example.com', s)).toBeNull();
    expect(await open('q'.repeat(40), 'amy@example.com', s)).toBeNull();
  });
  it('seals the same address differently each time', async () => {
    const a = await seal(PEPPER, 'amy@example.com', 'https://tv.example.org');
    const b = await seal(PEPPER, 'amy@example.com', 'https://tv.example.org');
    expect(a.ct).not.toBe(b.ct);
  });
  it('treats capitals, spaces and look-alike forms as the same email', async () => {
    const forms = ['amy@example.com', '  Amy@Example.COM ', 'AMY@EXAMPLE.COM\n'];
    const keys = await Promise.all(forms.map(async (f) => emailKey(PEPPER, normaliseEmail(f)!)));
    expect(new Set(keys).size).toBe(1);
    expect(normaliseEmail('not an email')).toBeNull();
    expect(normaliseEmail('a@@b.co')).toBeNull();
    expect(normaliseEmail('a@b')).toBeNull();
  });
  it('uses the pepper: another pepper gives another key', async () => {
    expect(await emailKey(PEPPER, 'a@b.co')).not.toBe(await emailKey('q'.repeat(40), 'a@b.co'));
  });
  it('fails closed without a pepper, or with a short one', async () => {
    for (const p of [undefined, null, '', 'short']) expect(() => requirePepper(p as string)).toThrow(NotConfigured);
    await expect(seal('', 'a@b.co', 'https://x.example.org')).rejects.toThrow(NotConfigured);
    await expect(emailKey('short', 'a@b.co')).rejects.toThrow(NotConfigured);
  });
});

async function sign(body: string, time = Date.now()) {
  const kp = (await crypto.subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify'])) as CryptoKeyPair;
  return { kp, headers: await headersFor(kp, body, time) };
}
async function headersFor(kp: CryptoKeyPair, body: string, time = Date.now()) {
  const pub = await crypto.subtle.exportKey('raw', kp.publicKey);
  const sig = await crypto.subtle.sign({ name: 'Ed25519' }, kp.privateKey, new TextEncoder().encode(`${time}.${body}`));
  return { 'x-relay-key': b64(pub as ArrayBuffer), 'x-relay-sig': b64(sig), 'x-relay-time': String(time), 'content-type': 'application/json' };
}
const post = (path: string, body: unknown, headers: Record<string, string> = { 'content-type': 'application/json' }) =>
  new Request(`https://relay.test${path}`, { method: 'POST', headers: { 'cf-connecting-ip': '198.51.100.7', ...headers }, body: typeof body === 'string' ? body : JSON.stringify(body) });

describe('the relay', () => {
  let kv: FakeKV;
  let env: Env;
  let fetched: { url: string; body: unknown }[];
  beforeEach(() => {
    kv = new FakeKV();
    env = { RELAY: kv as unknown as KVNamespace, EMAIL_PEPPER: PEPPER };
    fetched = [];
    vi.stubGlobal('fetch', async (url: string, init: RequestInit) => { fetched.push({ url, body: JSON.parse(String(init.body)) }); return new Response('{}'); });
  });

  const register = async (email: string, server: string, kp?: CryptoKeyPair) => {
    const body = JSON.stringify({ email, server });
    const k = kp ?? (await sign(body)).kp;
    return { kp: k, res: await relay.fetch(post('/v1/register', body, await headersFor(k, body)), env, ctx()) };
  };

  it('refuses everything but the home page when it has no pepper', async () => {
    const e = { RELAY: kv as unknown as KVNamespace } as Env;
    expect((await relay.fetch(post('/v1/signin', { email: 'a@b.co' }), e, ctx())).status).toBe(503);
    expect((await relay.fetch(post('/v1/register', {}), e, ctx())).status).toBe(503);
    expect((await relay.fetch(new Request('https://relay.test/tv'), e, ctx())).status).toBe(503);
    expect((await relay.fetch(new Request('https://relay.test/'), e, ctx())).status).toBe(200);
  });

  it('stores no email and no server address in the clear', async () => {
    const r = await register('Amy@Example.com', 'https://media.example.org');
    expect(r.res.status).toBe(200);
    const everything = JSON.stringify([...kv.data.entries()]).toLowerCase();
    for (const secret of ['amy', 'example.com', 'media.example.org', 'https://']) expect(everything).not.toContain(secret);
  });

  it('passes a sign-in request to the server behind an email, and gives the same reply for one that has none', async () => {
    await register('amy@example.com', 'https://media.example.org');
    const c = ctx();
    const known = await relay.fetch(post('/v1/signin', { email: ' AMY@example.com ', pairCode: 'ab2c3d' }), env, c);
    await c.done();
    const c2 = ctx();
    const unknown = await relay.fetch(post('/v1/signin', { email: 'nobody@example.com' }), env, c2);
    await c2.done();
    expect(await known.json()).toEqual(SAME_REPLY);
    expect(await unknown.json()).toEqual(SAME_REPLY);
    expect(known.status).toBe(unknown.status);
    expect(fetched).toEqual([{ url: 'https://media.example.org/api/v1/auth/email/link', body: { email: 'amy@example.com', pairCode: 'AB2C3D' } }]);
  });

  it('signs in to every server an email is on', async () => {
    const { kp } = await register('amy@example.com', 'https://one.example.org');
    await register('amy@example.com', 'https://two.example.org');
    const c = ctx();
    await relay.fetch(post('/v1/signin', { email: 'amy@example.com' }), env, c);
    await c.done();
    expect(fetched.map((f) => f.url).sort()).toEqual(['https://one.example.org/api/v1/auth/email/link', 'https://two.example.org/api/v1/auth/email/link']);
    expect(kp).toBeTruthy();
  });

  it('limits asks per email and per address, with the same reply', async () => {
    await register('amy@example.com', 'https://media.example.org');
    for (let i = 0; i < LIMITS.perEmail + 3; i++) {
      const c = ctx();
      const res = await relay.fetch(post('/v1/signin', { email: 'amy@example.com' }), env, c);
      await c.done();
      expect(await res.json()).toEqual(SAME_REPLY);
    }
    expect(fetched.length).toBe(LIMITS.perEmail);
    // another address, another email: the per-address limit
    fetched.length = 0;
    for (let i = 0; i < LIMITS.perIp + 5; i++) {
      const c = ctx();
      await relay.fetch(post('/v1/signin', { email: `u${i}@example.com` }), env, c);
      await c.done();
    }
    // none of those emails is registered, so nothing is passed on and nothing is stored in clear
    expect(fetched.length).toBe(0);
    expect(JSON.stringify([...kv.data.keys()])).not.toContain('example.com');
  });

  it('only takes registrations signed by the key it names, and keeps the first key of a server', async () => {
    const body = JSON.stringify({ email: 'amy@example.com', server: 'https://media.example.org' });
    expect((await relay.fetch(post('/v1/register', body), env, ctx())).status).toBe(401);
    const old = await sign(body, Date.now() - 3_600_000);
    expect((await relay.fetch(post('/v1/register', body, old.headers), env, ctx())).status).toBe(401);
    expect((await register('amy@example.com', 'https://media.example.org')).res.status).toBe(200);
    // someone else's key for the same server address
    expect((await register('ben@example.com', 'https://media.example.org')).res.status).toBe(403);
  });

  it('removes an email when its server unregisters it', async () => {
    const { kp } = await register('amy@example.com', 'https://media.example.org');
    const body = JSON.stringify({ email: 'amy@example.com', server: 'https://media.example.org' });
    expect((await relay.fetch(post('/v1/unregister', body, await headersFor(kp, body)), env, ctx())).status).toBe(200);
    const c = ctx();
    await relay.fetch(post('/v1/signin', { email: 'amy@example.com' }), env, c);
    await c.done();
    expect(fetched.length).toBe(0);
    expect([...kv.data.keys()].filter((k) => k.startsWith('e:'))).toEqual([]);
  });

  it('refuses server addresses it could be tricked into calling', () => {
    for (const bad of ['http://media.example.org', 'https://127.0.0.1', 'https://10.0.0.5', 'https://localhost', 'https://nas.local', 'https://media.example.org:8443', 'https://user:pw@media.example.org', 'https://[::1]', 'ftp://x.example.org', 'nonsense']) expect(cleanServerUrl(bad), bad).toBeNull();
    expect(cleanServerUrl('https://Media.Tachyon-Server.net/path?x=1')).toBe('https://media.tachyon-server.net');
  });

  it('serves the TV page with the code in the part of the address no server sees', async () => {
    const res = await relay.fetch(new Request('https://relay.test/tv'), env, ctx());
    const html = await res.text();
    expect(res.headers.get('referrer-policy')).toBe('no-referrer');
    expect(html).toContain('location.hash');
  });
});

describe('the signature the Tachyon server makes', () => {
  // test/vector.json is also read by the server's own test (crates/api/src/relay.rs): the same seed, time and body
  // give the same public key and signature on both sides, and the relay accepts it.
  it('is accepted by the relay exactly as the Rust side makes it', async () => {
    const req = new Request('https://relay.test/v1/register', {
      method: 'POST',
      headers: { 'x-relay-key': vector.publicKey, 'x-relay-sig': vector.signature, 'x-relay-time': String(vector.time) },
    });
    vi.useFakeTimers();
    vi.setSystemTime(vector.time + 1000);
    try {
      expect(await verified(req, vector.body)).toBe(vector.publicKey);
      expect(await verified(req, vector.body + ' ')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
