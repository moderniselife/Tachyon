/** The web address of a library item, for the Share button: the server's address plus the page's route.
 * `kind` is what the page is: a film, show or episode (/title), an album, a book or an audiobook (/listen). */
export type ShareKind = 'title' | 'album' | 'book' | 'audiobook';

const ROUTE: Record<ShareKind, string> = { title: 'title', album: 'album', book: 'book', audiobook: 'listen' };

/** Added to shared links: a phone or tablet that opens one tries the Tachyon app first (see shareAppLink). */
export const SHARED = '?from=share';

export function titleLink(kind: ShareKind, id: string, origin: string): string {
  return `${origin.replace(/\/+$/, '')}/${ROUTE[kind]}/${encodeURIComponent(id)}${SHARED}`;
}
