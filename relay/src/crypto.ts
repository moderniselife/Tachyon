// What the relay keeps about an email, and how. Nothing here is readable without the email itself:
//
//   key   = HMAC-SHA256(pepper, "email:" + normalised email)          (hex)
//   value = AES-256-GCM of the server's address, under
//           HMAC-SHA256(pepper, "seal:" + normalised email)           (the key is derived from the email)
//
// So the store holds neither an email nor an address in the clear, and someone who copies it cannot
// read it without both the email and the pepper (a Worker secret, never in the store or the repo).
// A missing or short pepper is an error everywhere: the relay fails closed rather than falling back
// to something guessable.

const enc = new TextEncoder();
const dec = new TextDecoder();

export class NotConfigured extends Error {
  constructor() {
    super('the relay has no EMAIL_PEPPER');
  }
}

/** The pepper, or a refusal. Must be at least 32 characters. */
export function requirePepper(p: string | undefined | null): string {
  if (typeof p !== 'string' || p.length < 32) throw new NotConfigured();
  return p;
}

/** Trimmed, lower case, one @ with a dot after it; null for anything else. Same rule as the server's. */
export function normaliseEmail(raw: string): string | null {
  if (typeof raw !== 'string') return null;
  const e = raw.normalize('NFKC').trim().toLowerCase();
  if (e.length > 254 || /\s/.test(e)) return null;
  const at = e.indexOf('@');
  if (at < 1 || e.indexOf('@', at + 1) !== -1) return null;
  const domain = e.slice(at + 1);
  if (!domain.includes('.') || domain.startsWith('.') || domain.endsWith('.')) return null;
  return e;
}

const hex = (b: ArrayBuffer | Uint8Array) => [...new Uint8Array(b as ArrayBuffer)].map((x) => x.toString(16).padStart(2, '0')).join('');
export const b64 = (b: ArrayBuffer | Uint8Array) => btoa(String.fromCharCode(...new Uint8Array(b as ArrayBuffer)));
export const unb64 = (s: string) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));

async function hmac(pepper: string, data: string): Promise<ArrayBuffer> {
  const key = await crypto.subtle.importKey('raw', enc.encode(pepper), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return crypto.subtle.sign('HMAC', key, enc.encode(data));
}

/** The storage key for an email (hex). */
export async function emailKey(pepper: string, email: string): Promise<string> {
  return hex(await hmac(requirePepper(pepper), 'email:' + email));
}

/** An opaque id for a server address or an IP, for counting and for telling servers apart. */
export async function opaqueId(pepper: string, kind: string, value: string): Promise<string> {
  return hex(await hmac(requirePepper(pepper), kind + ':' + value)).slice(0, 40);
}

async function sealKey(pepper: string, email: string): Promise<CryptoKey> {
  const raw = await hmac(requirePepper(pepper), 'seal:' + email);
  return crypto.subtle.importKey('raw', raw, 'AES-GCM', false, ['encrypt', 'decrypt']);
}

export interface Sealed {
  iv: string;
  ct: string;
}

/** Encrypts `address` so only someone who knows `email` (and the pepper) can read it. */
export async function seal(pepper: string, email: string, address: string): Promise<Sealed> {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, await sealKey(pepper, email), enc.encode(address));
  return { iv: b64(iv), ct: b64(ct) };
}

/** The address, or null when `email` is not the one it was sealed under (or it was changed). */
export async function open(pepper: string, email: string, s: Sealed): Promise<string | null> {
  try {
    const pt = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: unb64(s.iv) }, await sealKey(pepper, email), unb64(s.ct));
    return dec.decode(pt);
  } catch (e) {
    if (e instanceof NotConfigured) throw e;
    return null;
  }
}
