// The mail the relay sends. Every template is fixed: the only things put into one are a server's name, a server
// address and a link, all escaped, and the link is checked against that server's registered address first.

/** Mail goes out from this address (Cloudflare Email Service, set up for the domain). */
export const FROM = 'signin@tachyon.mojolayers.com';

/** What the Worker's `send_email` binding takes (Cloudflare Email Service). */
export interface Mail {
  send(message: { from: string; to: string; subject: string; text: string; html: string }): Promise<unknown>;
}

export interface Message {
  subject: string;
  text: string;
  html: string;
}

const ESCAPES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
export const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ESCAPES[c]);

/** A server's name for display: plain text, one line, at most 60 characters. */
export function cleanName(raw: unknown): string {
  // eslint-disable-next-line no-control-regex
  const n = (typeof raw === 'string' ? raw : '').normalize('NFKC').replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029\u202a-\u202e\u2066-\u2069]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 60);
  return n || 'your Tachyon server';
}

/**
 * The link to open, if it is on `server` (the address the server registered, `https://host`): https, the same host,
 * no login in it, and a path under that host. Anything else is null.
 */
export function linkOn(server: string, raw: unknown): string | null {
  if (typeof raw !== 'string' || raw.length > 2000 || !raw.startsWith(server + '/')) return null;
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return null;
  }
  if (u.origin !== server || u.username || u.password) return null;
  // what the server's own links look like: no whitespace, nothing a mail client could misread
  return /^[\x21-\x7e]+$/.test(raw) && !/["'<>`\\]/.test(raw) ? raw : null;
}

const page = (title: string, paragraphs: string[], button?: { label: string; href: string }) =>
  `<!doctype html><html><body style="font-family:system-ui,sans-serif;max-width:32rem;margin:0 auto;padding:24px;color:#14161a">` +
  `<h2 style="margin:0 0 16px">${esc(title)}</h2>` +
  paragraphs.map((p) => `<p style="line-height:1.5">${p}</p>`).join('') +
  (button ? `<p><a href="${esc(button.href)}" style="display:inline-block;background:#0f766e;color:#fff;padding:12px 20px;border-radius:10px;text-decoration:none;font-weight:600">${esc(button.label)}</a></p>` : '') +
  `</body></html>`;

/** "Sign in to <name>": the link a server made, valid for 15 minutes (the server enforces that). */
export function signInMail(name: string, link: string): Message {
  return {
    subject: `Sign in to ${name}`,
    text: `Open this link to sign in to ${name}:\n${link}\n\nIt works once, for 15 minutes. If you did not ask for it, ignore this email: nobody can sign in without it.\n`,
    html: page(`Sign in to ${name}`, ['Open the link below to sign in. It works once, for 15 minutes.', 'If you did not ask for it, ignore this email: nobody can sign in without it.'], { label: 'Sign in', href: link }),
  };
}
