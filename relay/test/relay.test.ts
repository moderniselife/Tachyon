import { beforeEach, describe, expect, it, vi } from 'vitest';
import relay, { cleanServerUrl, LIMITS, SAME_REPLY, verified, type Env } from '../src/index';
import vector from './vector.json';
import { cleanName, linkOn } from '../src/mail';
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
  type Mail = { from: string; to: string; subject: string; text: string; html: string };
  let sent: Mail[];
  /** The confirmation mails ("... wants to let you sign in with this email"), kept apart from the sign-in links. */
  let asked: Mail[];
  beforeEach(() => {
    kv = new FakeKV();
    sent = [];
    asked = [];
    env = { RELAY: kv as unknown as KVNamespace, EMAIL_PEPPER: PEPPER, EMAIL: { send: async (m) => { (m.subject.includes('wants to let you sign in') ? asked : sent).push(m); } } };
    fetched = [];
    vi.stubGlobal('fetch', async (url: string, init: RequestInit) => { fetched.push({ url, body: JSON.parse(String(init.body)) }); return new Response('{}'); });
  });

  /** Registers an email like a server does; `confirm: true` (the default) then opens "Confirm" in the mail the owner got. */
  const register = async (email: string, server: string, kp?: CryptoKeyPair, opts: { confirm?: boolean; name?: string } = {}) => {
    const body = JSON.stringify({ email, server, ...(opts.name ? { name: opts.name } : {}) });
    const k = kp ?? (await sign(body)).kp;
    const res = await relay.fetch(post('/v1/register', body, await headersFor(k, body)), env, ctx());
    if (res.status === 200 && opts.confirm !== false) {
      const mail = asked.filter((m) => m.to === normaliseEmail(email)).pop();
      if (mail) expect((await answer(tokenIn(mail), 'confirm')).status).toBe(200);
    }
    return { kp: k, res };
  };
  const tokenIn = (m: Mail) => /#t=([0-9a-f]{64})/.exec(m.text)![1];
  const answer = (token: string, action: string) => relay.fetch(post('/v1/confirm', { token, action }), env, ctx());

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
    for (const secret of ['amy@', 'example.com', 'media.example.org', 'https://']) expect(everything).not.toContain(secret);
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

  describe('confirming an email before anything is forwarded', () => {
    const SERVER = 'https://media.example.org';
    const ask = async (email = 'amy@example.com') => {
      const c = ctx();
      const res = await relay.fetch(post('/v1/signin', { email }), env, c);
      await c.done();
      return res;
    };

    it('emails the owner when a server first registers, and forwards nothing until they confirm', async () => {
      const { kp } = await register('Amy@Example.com', SERVER, undefined, { confirm: false, name: 'Amy\'s <i>TV</i>' });
      expect(asked.length).toBe(1);
      const m = asked[0];
      expect(m.to).toBe('amy@example.com');
      expect(m.from).toBe('signin@tachyon.mojolayers.com');
      expect(m.subject).toBe('Amy\'s <i>TV</i> wants to let you sign in with this email');
      expect(m.html).not.toContain('<i>');
      expect(m.html).toContain('This wasn&#39;t me');
      expect(m.text).toContain('https://relay.test/confirm#t=');
      expect(m.text).toContain(SERVER);
      // not confirmed: no sign-in is passed on, and no link is mailed
      await ask();
      expect(fetched.length).toBe(0);
      expect((await deliver(kp, { email: 'amy@example.com', server: SERVER, link: `${SERVER}/x` })).status).toBe(404);
      expect(sent.length).toBe(0);
      // confirmed: both work
      expect((await answer(tokenIn(m), 'confirm')).status).toBe(200);
      await ask('amy@example.com');
      expect(fetched.length).toBe(1);
      expect((await deliver(kp, { email: 'amy@example.com', server: SERVER, link: `${SERVER}/x` })).status).toBe(200);
      expect(sent.length).toBe(1);
    });

    it('does not ask again when an already confirmed email is registered again', async () => {
      const { kp } = await register('amy@example.com', SERVER);
      expect(asked.length).toBe(1);
      await register('amy@example.com', SERVER, kp, { confirm: false });
      await register('amy@example.com', SERVER, kp, { confirm: false });
      expect(asked.length).toBe(1);
      await ask();
      expect(fetched.length).toBe(1);
    });

    it('does not nag about an unconfirmed email on every daily registration, but asks again after a day', async () => {
      const { kp } = await register('amy@example.com', SERVER, undefined, { confirm: false });
      await register('amy@example.com', SERVER, kp, { confirm: false });
      expect(asked.length).toBe(1);
      vi.useFakeTimers({ toFake: ['Date'] });
      vi.setSystemTime(Date.now() + 21 * 3_600_000);
      try {
        // a signature made now, since the relay only takes fresh ones
        await register('amy@example.com', SERVER, kp, { confirm: false });
      } finally {
        vi.useRealTimers();
      }
      expect(asked.length).toBe(2);
    });

    it('"This wasn\'t me" deletes the entry and keeps that server out for 30 days, but not another server', async () => {
      const { kp } = await register('amy@example.com', SERVER, undefined, { confirm: false });
      expect((await answer(tokenIn(asked[0]), 'deny')).status).toBe(200);
      expect([...kv.data.keys()].filter((k) => k.startsWith('e:'))).toEqual([]);
      // the same server tries again: accepted quietly, kept nowhere, nothing mailed
      const again = await register('amy@example.com', SERVER, kp, { confirm: false });
      expect(again.res.status).toBe(200);
      expect(asked.length).toBe(1);
      expect([...kv.data.keys()].filter((k) => k.startsWith('e:'))).toEqual([]);
      await ask();
      expect(fetched.length).toBe(0);
      // the block ends after 30 days (the store expires the key), and another server was never blocked
      const block = [...kv.data.keys()].find((k) => k.startsWith('b:'))!;
      kv.data.delete(block);
      expect((await register('amy@example.com', SERVER, kp, { confirm: false })).res.status).toBe(200);
      expect(asked.length).toBe(2);
      await register('amy@example.com', 'https://other.example.org', undefined, { confirm: false });
      expect(asked.length).toBe(3);
    });

    it('sets the 30 days and the 7 days on what it stores', async () => {
      const puts: Record<string, number | undefined> = {};
      const put = kv.put.bind(kv);
      kv.put = async (k: string, v: string, o?: { expirationTtl?: number }) => { puts[k.slice(0, 2)] = o?.expirationTtl ?? puts[k.slice(0, 2)]; await put(k, v); };
      await register('amy@example.com', SERVER, undefined, { confirm: false });
      expect(puts['t:']).toBe(7 * 86400);
      await answer(tokenIn(asked[0]), 'deny');
      expect(puts['b:']).toBe(30 * 86400);
    });

    it('a link works once, and only a real token works', async () => {
      await register('amy@example.com', SERVER, undefined, { confirm: false });
      const t = tokenIn(asked[0]);
      expect((await answer('0'.repeat(64), 'confirm')).status).toBe(404);
      expect((await answer('nonsense', 'confirm')).status).toBe(404);
      expect((await answer(t, 'confirm')).status).toBe(200);
      expect((await answer(t, 'deny')).status).toBe(404);
      await ask();
      expect(fetched.length).toBe(1);
    });

    it('limits confirmation emails per email and per server', async () => {
      for (let i = 0; i < LIMITS.confirmPerEmail + 2; i++) await register('amy@example.com', `https://s${i}.example.org`, undefined, { confirm: false });
      expect(asked.length).toBe(LIMITS.confirmPerEmail);
      // the rest are kept, to be asked again later (not forwarded)
      expect([...kv.data.keys()].filter((k) => k.startsWith('e:')).length).toBe(1);
      asked.length = 0;
      const body = (e: string) => JSON.stringify({ email: e, server: 'https://busy.example.org' });
      const kp = (await sign('x')).kp;
      for (let i = 0; i < LIMITS.confirmPerServer + 4; i++) {
        const b = body(`u${i}@example.com`);
        await relay.fetch(post('/v1/register', b, await headersFor(kp, b)), env, ctx());
      }
      expect(asked.length).toBe(LIMITS.confirmPerServer);
    });

    it('stores no token, email or server address in the clear', async () => {
      await register('amy@example.com', SERVER, undefined, { confirm: false });
      const token = tokenIn(asked[0]);
      await answer(token, 'deny');
      await register('ben@example.com', SERVER, undefined, { confirm: false }).catch(() => undefined);
      const everything = JSON.stringify([...kv.data.entries()]).toLowerCase();
      for (const secret of ['amy@', 'ben@', 'example', token]) expect(everything).not.toContain(secret);
    });

    it('serves a page that does nothing until a button is pressed', async () => {
      const res = await relay.fetch(new Request('https://relay.test/confirm'), env, ctx());
      const html = await res.text();
      expect(res.headers.get('referrer-policy')).toBe('no-referrer');
      expect(html).toContain('location.hash');
      expect(html).toContain("addEventListener('click'");
    });
  });

  const deliver = async (kp: CryptoKeyPair, body: Record<string, unknown>) => {
    const raw = JSON.stringify(body);
    return relay.fetch(post('/v1/deliver', raw, await headersFor(kp, raw)), env, ctx());
  };

  describe('sending the sign-in link', () => {
    const SERVER = 'https://media.example.org';
    const link = `${SERVER}/email-sign-in?token=abc123&pair=AB2C3D`;

    it('mails the link to the email asked for, in the fixed template, from the relay address', async () => {
      const { kp } = await register('Amy@Example.com', SERVER);
      const res = await deliver(kp, { email: ' AMY@example.com ', server: SERVER, name: 'Amy\'s <b>TV</b> & co', link });
      expect(res.status).toBe(200);
      expect(sent.length).toBe(1);
      const m = sent[0];
      expect(m.from).toBe('signin@tachyon.mojolayers.com');
      expect(m.to).toBe('amy@example.com');
      expect(m.subject).toBe('Sign in to Amy\'s <b>TV</b> & co');
      expect(m.text).toContain(link);
      expect(m.html).toContain(`href="${link.replace("&", "&amp;")}"`);
      // the name is escaped in the page and cannot add markup
      expect(m.html).not.toContain('<b>');
      expect(m.html).toContain('Amy&#39;s &lt;b&gt;TV&lt;/b&gt; &amp; co');
    });

    it('does not take a name that could break the subject line', () => {
      expect(cleanName('Home\r\nBcc: x@y.z')).toBe('Home Bcc: x@y.z');
      expect(cleanName('x'.repeat(200)).length).toBe(60);
      expect(cleanName(undefined)).toBe('your Tachyon server');
    });

    it('refuses a link that is not on the server it was registered under', async () => {
      const { kp } = await register('amy@example.com', SERVER);
      for (const bad of [
        'https://evil.example.net/email-sign-in?token=x',
        `${SERVER}.evil.example.net/x`,
        'https://media.example.org@evil.example.net/x',
        `${SERVER}@evil.example.net/x`,
        'http://media.example.org/x',
        `${SERVER}`,
        `${SERVER}/x" onclick="y`,
        `${SERVER}/x y`,
        `${SERVER}/x<script>`,
        'javascript:alert(1)',
        42,
        null,
      ]) {
        const res = await deliver(kp, { email: 'amy@example.com', server: SERVER, link: bad });
        expect(res.status, String(bad)).toBe(400);
      }
      expect(sent.length).toBe(0);
      expect(linkOn(SERVER, link)).toBe(link);
    });

    it('only mails an email that the server is registered for, and only for the server that signed', async () => {
      const { kp } = await register('amy@example.com', SERVER);
      // another email the server never registered
      expect((await deliver(kp, { email: 'ben@example.com', server: SERVER, link })).status).toBe(404);
      // a server that registered a different email
      const other = await register('ben@example.com', 'https://other.example.org');
      expect((await deliver(other.kp, { email: 'amy@example.com', server: 'https://other.example.org', link: 'https://other.example.org/x' })).status).toBe(404);
      // someone else's key for this server, an unsigned call, and a call about a server that never registered
      const stranger = (await sign('x')).kp;
      expect((await deliver(stranger, { email: 'amy@example.com', server: SERVER, link })).status).toBe(403);
      expect((await relay.fetch(post('/v1/deliver', { email: 'amy@example.com', server: SERVER, link }), env, ctx())).status).toBe(401);
      expect((await deliver(stranger, { email: 'amy@example.com', server: 'https://never.example.org', link: 'https://never.example.org/x' })).status).toBe(403);
      expect(sent.length).toBe(0);
    });

    it('sends no more than the limit an hour to one email, however many servers it is on', async () => {
      const servers = ['https://one.example.org', 'https://two.example.org', 'https://three.example.org'];
      const kps: CryptoKeyPair[] = [];
      for (const s of servers) kps.push((await register('amy@example.com', s)).kp);
      let refused = 0;
      for (let i = 0; i < LIMITS.sendPerEmail + 3; i++) {
        const k = i % servers.length;
        const res = await deliver(kps[k], { email: 'amy@example.com', server: servers[k], link: `${servers[k]}/x` });
        if (res.status === 429) refused++;
      }
      expect(sent.length).toBe(LIMITS.sendPerEmail);
      expect(refused).toBe(3);
    });

    it('says so when the relay has no way to send mail', async () => {
      const { kp } = await register('amy@example.com', SERVER);
      delete env.EMAIL;
      expect((await deliver(kp, { email: 'amy@example.com', server: SERVER, link })).status).toBe(503);
    });

    it('says so when sending fails, and does not say it was sent', async () => {
      const { kp } = await register('amy@example.com', SERVER);
      env.EMAIL = { send: async () => { throw new Error('boom'); } };
      expect((await deliver(kp, { email: 'amy@example.com', server: SERVER, link })).status).toBe(502);
    });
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
