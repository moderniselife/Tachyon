/** What a TV's sign-in QR code holds, and how to read it (or a typed code). */

const ALPHABET = /^[ABCDEFGHJKMNPQRSTUVWXYZ23456789]{6}$/;

/** A code as typed: letters and digits only, upper case ("ab2-c3d" is "AB2C3D"). */
export function normaliseCode(text: string): string {
  return text.replace(/[^a-zA-Z0-9]/g, '').toUpperCase();
}

export function isPairCode(text: string): boolean {
  return ALPHABET.test(normaliseCode(text));
}

/** The QR code a TV shows: `tachyon://pair?s=<server URL>&c=<code>`. */
export function pairLink(server: string, code: string): string {
  return `tachyon://pair?s=${encodeURIComponent(server)}&c=${encodeURIComponent(code)}`;
}

export interface PairTarget {
  code: string;
  /** The server the TV is waiting on, when the link says (a typed code has none). */
  server: string | null;
}

/** A scanned link or a typed code; null when it is neither. */
export function parsePairInput(text: string): PairTarget | null {
  const t = text.trim();
  if (!t) return null;
  if (isPairCode(t)) return { code: normaliseCode(t), server: null };
  let u: URL;
  try {
    u = new URL(t);
  } catch {
    return null;
  }
  const isApp = u.protocol === 'tachyon:' && u.hostname === 'pair';
  const isWeb = (u.protocol === 'http:' || u.protocol === 'https:') && u.pathname.replace(/\/+$/, '') === '/pair';
  if (!isApp && !isWeb) return null;
  const code = normaliseCode(u.searchParams.get('c') ?? '');
  if (!ALPHABET.test(code)) return null;
  let server = isApp ? u.searchParams.get('s') : u.origin;
  if (server) {
    try {
      const s = new URL(server);
      server = s.protocol === 'http:' || s.protocol === 'https:' ? s.origin : null;
    } catch {
      server = null;
    }
  }
  return { code, server: server || null };
}

/** Whether a scanned link is for this server (no server in the link: assume yes). */
export function sameServer(target: PairTarget, here: string): boolean {
  if (!target.server) return true;
  try {
    return new URL(target.server).origin === new URL(here).origin;
  } catch {
    return false;
  }
}

/** The relay's page for a TV (a phone types an email there). The code is after the "#", which no server is sent. */
export function relayTvLink(relayUrl: string, code: string): string {
  return `${relayUrl.replace(/\/+$/, '')}/tv#c=${normaliseCode(code)}`;
}
