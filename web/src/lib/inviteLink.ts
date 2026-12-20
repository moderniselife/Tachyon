/** Where the invite landing page lives. ONE place to change when the domain is settled (see landing/README.md). */
export const LANDING_URL = 'https://join.tachyon.mojolayers.com/join';

/** `<landing>#s=<server URL>&c=<code>&n=<server name>`: what follows `#` never leaves the browser. */
export function joinLink(server: string, code: string, name = '', landing = LANDING_URL): string {
  const enc = (s: string) => encodeURIComponent(s).replace(/[!'()*.~-]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
  return `${landing}#s=${enc(server.replace(/\/+$/, ''))}&c=${enc(code)}${name ? `&n=${enc(name)}` : ''}`;
}
