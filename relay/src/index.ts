import { emailKey, normaliseEmail, NotConfigured, open, opaqueId, requirePepper, seal, unb64, type Sealed } from './crypto';
import { TV_PAGE } from './page';
import { cleanName, FROM, linkOn, signInMail, type Mail } from './mail';

// The relay: finds the servers behind an email, passes a sign-in request on, and sends the link the server
// makes. It mails only a link to the email that was asked for, from a server registered for that email, and only
// a link on that server's own registered address, always in a fixed template (mail.ts): it is not a way to send
// mail to anyone. It never signs anyone in, and stores nothing readable (see crypto.ts). Servers register the confirmed emails of their
// users, signed with their own key; a device with only an email asks here which servers to ask.

export interface Env {
  RELAY: KVNamespace;
  /** Worker secret. Without it every route but the home page refuses. */
  EMAIL_PEPPER?: string;
  /** Cloudflare Email Service (the `send_email` binding). Without it nothing is mailed. */
  EMAIL?: Mail;
}

export const SAME_REPLY = { ok: true, message: 'If that email has an account, a link is on its way.' };
/** Asks to the relay per email and per address an hour. */
export const LIMITS = { perEmail: 5, perIp: 20, registerPerIp: 600, /** sign-in mails an hour to one email, from all servers together, and from one server to anyone */ sendPerEmail: 6, sendPerServer: 120 };
const MAX_SERVERS_PER_EMAIL = 20;
const MAX_SKEW_MS = 5 * 60 * 1000;

interface Entry extends Sealed {
  /** opaqueId of the server address: tells entries apart without revealing the address. */
  id: string;
}

const json = (body: unknown, status = 200, extra: Record<string, string> = {}) =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json', 'cache-control': 'no-store', ...extra } });

/** https, a real host name (no IP, no local names), no login in it, the default port. Servers are reached from the internet, so nothing else is useful, and nothing else is safe to fetch. */
export function cleanServerUrl(raw: string): string | null {
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return null;
  }
  if (u.protocol !== 'https:' || u.username || u.password || u.port) return null;
  const h = u.hostname.toLowerCase();
  if (!h.includes('.') || /^[\d.]+$/.test(h) || h.includes(':') || h.startsWith('[')) return null;
  if (/(^|\.)(local|localhost|internal|lan|home|corp|test|invalid|example)$/.test(h)) return null;
  return `https://${h}`;
}

async function hit(env: Env, pepper: string, scope: string, who: string, limit: number): Promise<boolean> {
  const hour = Math.floor(Date.now() / 3_600_000);
  const key = `rl:${scope}:${await opaqueId(pepper, scope, who)}:${hour}`;
  const n = parseInt((await env.RELAY.get(key)) ?? '0', 10) || 0;
  if (n >= limit) return false;
  await env.RELAY.put(key, String(n + 1), { expirationTtl: 7200 });
  return true;
}

async function readJson(req: Request): Promise<Record<string, unknown> | null> {
  try {
    const t = await req.text();
    if (t.length > 4096) return null;
    const v = JSON.parse(t) as unknown;
    return v && typeof v === 'object' ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

async function entries(env: Env, key: string): Promise<Entry[]> {
  const raw = await env.RELAY.get(`e:${key}`);
  if (!raw) return [];
  try {
    return JSON.parse(raw) as Entry[];
  } catch {
    return [];
  }
}

/** A device asks for a link. The answer never depends on whether the email is known. */
async function signIn(req: Request, env: Env, ctx: { waitUntil(p: Promise<unknown>): void }, pepper: string): Promise<Response> {
  const body = await readJson(req);
  const email = normaliseEmail(String(body?.email ?? ''));
  if (!email) return json({ error: 'that does not look like an email address' }, 400);
  const pair = typeof body?.pairCode === 'string' ? body.pairCode.toUpperCase().replace(/[^A-Z0-9]/g, '') : '';
  const ip = req.headers.get('cf-connecting-ip') ?? 'unknown';
  const ek = await emailKey(pepper, email);
  // too many asks: the same reply, and nothing passed on, so the limit itself tells nothing either
  const ok = (await hit(env, pepper, 'ip', ip, LIMITS.perIp)) && (await hit(env, pepper, 'email', ek, LIMITS.perEmail));
  if (!ok) return json(SAME_REPLY);
  const list = await entries(env, ek);
  for (const e of list) {
    const addr = await open(pepper, email, e);
    if (!addr) continue;
    const target = cleanServerUrl(addr);
    if (!target) continue;
    ctx.waitUntil(
      fetch(`${target}/api/v1/auth/email/link`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-tachyon-relay': '1' },
        body: JSON.stringify(pair.length === 6 ? { email, pairCode: pair } : { email }),
        signal: AbortSignal.timeout(8000),
      }).catch(() => undefined),
    );
  }
  return json(SAME_REPLY);
}

/** Checks that a registration was signed by the key it names, within the last few minutes. */
export async function verified(req: Request, raw: string): Promise<string | null> {
  const key = req.headers.get('x-relay-key');
  const sig = req.headers.get('x-relay-sig');
  const time = Number(req.headers.get('x-relay-time'));
  if (!key || !sig || !Number.isFinite(time) || Math.abs(Date.now() - time) > MAX_SKEW_MS) return null;
  try {
    const pk = await crypto.subtle.importKey('raw', unb64(key), { name: 'Ed25519' }, false, ['verify']);
    const good = await crypto.subtle.verify({ name: 'Ed25519' }, pk, unb64(sig), new TextEncoder().encode(`${time}.${raw}`));
    return good ? key : null;
  } catch {
    return null;
  }
}

/** A server adds or removes an email it has confirmed. The first key a server address registers with is the one it keeps. */
async function register(req: Request, env: Env, pepper: string, remove: boolean): Promise<Response> {
  const ip = req.headers.get('cf-connecting-ip') ?? 'unknown';
  if (!(await hit(env, pepper, 'reg', ip, LIMITS.registerPerIp))) return json({ error: 'too many requests' }, 429);
  const raw = await req.text();
  if (raw.length > 4096) return json({ error: 'too large' }, 413);
  const key = await verified(req, raw);
  if (!key) return json({ error: 'not signed' }, 401);
  let body: Record<string, unknown>;
  try {
    body = JSON.parse(raw) as Record<string, unknown>;
  } catch {
    return json({ error: 'bad request' }, 400);
  }
  const email = normaliseEmail(String(body.email ?? ''));
  const server = cleanServerUrl(String(body.server ?? ''));
  if (!email || !server) return json({ error: 'bad request' }, 400);
  const id = await opaqueId(pepper, 'server', server);
  const known = await env.RELAY.get(`s:${id}`);
  if (known && known !== key) return json({ error: 'this server is registered with another key' }, 403);
  if (!known) await env.RELAY.put(`s:${id}`, key);
  const ek = await emailKey(pepper, email);
  let list = (await entries(env, ek)).filter((e) => e.id !== id);
  if (!remove) {
    if (list.length >= MAX_SERVERS_PER_EMAIL) return json({ error: 'too many servers for that email' }, 409);
    list.push({ id, ...(await seal(pepper, email, server)) });
  }
  if (list.length) await env.RELAY.put(`e:${ek}`, JSON.stringify(list));
  else await env.RELAY.delete(`e:${ek}`);
  return json({ ok: true });
}

/** A server hands over the link it made for an email: the relay mails it (only to that email, only for a link on that server). */
async function deliver(req: Request, env: Env, pepper: string): Promise<Response> {
  const ip = req.headers.get('cf-connecting-ip') ?? 'unknown';
  if (!(await hit(env, pepper, 'reg', ip, LIMITS.registerPerIp))) return json({ error: 'too many requests' }, 429);
  const raw = await req.text();
  if (raw.length > 4096) return json({ error: 'too large' }, 413);
  const key = await verified(req, raw);
  if (!key) return json({ error: 'not signed' }, 401);
  let body: Record<string, unknown>;
  try {
    body = JSON.parse(raw) as Record<string, unknown>;
  } catch {
    return json({ error: 'bad request' }, 400);
  }
  const email = normaliseEmail(String(body.email ?? ''));
  const server = cleanServerUrl(String(body.server ?? ''));
  if (!email || !server) return json({ error: 'bad request' }, 400);
  const id = await opaqueId(pepper, 'server', server);
  if ((await env.RELAY.get(`s:${id}`)) !== key) return json({ error: 'this server is not registered with this key' }, 403);
  const ek = await emailKey(pepper, email);
  const mine = (await entries(env, ek)).find((e) => e.id === id);
  if (!mine || (await open(pepper, email, mine)) !== server) return json({ error: 'this server is not registered for that email' }, 404);
  const link = linkOn(server, body.link);
  if (!link) return json({ error: 'the link is not on this server' }, 400);
  if (!env.EMAIL) return json({ error: 'the relay cannot send mail' }, 503);
  if (!(await hit(env, pepper, 'send-email', ek, LIMITS.sendPerEmail)) || !(await hit(env, pepper, 'send-server', id, LIMITS.sendPerServer))) return json({ error: 'too many emails' }, 429);
  const mail = signInMail(cleanName(body.name), link);
  try {
    await env.EMAIL.send({ from: FROM, to: email, ...mail });
  } catch {
    return json({ error: 'the email could not be sent' }, 502);
  }
  return json({ ok: true });
}

export default {
  async fetch(req: Request, env: Env, ctx: { waitUntil(p: Promise<unknown>): void }): Promise<Response> {
    const url = new URL(req.url);
    if (req.method === 'GET' && url.pathname === '/') return new Response('Tachyon sign-in relay', { headers: { 'content-type': 'text/plain' } });
    let pepper: string;
    try {
      pepper = requirePepper(env.EMAIL_PEPPER);
    } catch (e) {
      if (e instanceof NotConfigured) return json({ error: 'the relay is not set up' }, 503);
      throw e;
    }
    if (req.method === 'GET' && url.pathname === '/tv') return new Response(TV_PAGE, { headers: { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store', 'referrer-policy': 'no-referrer', 'content-security-policy': "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'" } });
    if (req.method === 'POST' && url.pathname === '/v1/signin') return signIn(req, env, ctx, pepper);
    if (req.method === 'POST' && url.pathname === '/v1/register') return register(req, env, pepper, false);
    if (req.method === 'POST' && url.pathname === '/v1/deliver') return deliver(req, env, pepper);
    if (req.method === 'POST' && url.pathname === '/v1/unregister') return register(req, env, pepper, true);
    return json({ error: 'not found' }, 404);
  },
};

