/** Links that open the Tachyon app from a web page: the Android and iPhone/iPad apps handle
 * tachyon://party/CODE and tachyon://live/ID. */
export function appLink(kind: 'party' | 'live', id: string): string {
  return `tachyon://${kind}/${encodeURIComponent(id)}`;
}

/** The "Open in app" button is for phones and tablets with a Tachyon app: Android, iPhone and iPad
 * (an iPad asking for the desktop site says "Macintosh" but has a touch screen). */
export function canOpenInApp(
  ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent,
  touchPoints: number = typeof navigator === 'undefined' ? 0 : navigator.maxTouchPoints ?? 0,
): boolean {
  if (/Android|iPhone|iPad|iPod/i.test(ua)) return true;
  return /Macintosh/i.test(ua) && touchPoints > 1;
}

/**
 * A watch party invite (/party/CODE) opened on a phone or tablet goes straight to the app, so the
 * friend doesn't have to find Join a watch party and type the code. Android gets an intent link
 * that falls back to this page when the app isn't installed; iPhone and iPad get the app's own
 * link. Null where there is no app to open, or the link isn't an invite.
 */
export function inviteAppLink(
  url: string,
  ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent,
  touchPoints: number = typeof navigator === 'undefined' ? 0 : navigator.maxTouchPoints ?? 0,
): string | null {
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  const m = /^\/party\/([A-Za-z0-9]{6})\/?$/.exec(u.pathname);
  if (!m || !canOpenInApp(ua, touchPoints)) return null;
  const code = m[1].toUpperCase();
  if (/Android/i.test(ua)) {
    return `intent://party/${code}#Intent;scheme=tachyon;package=dev.tachyon.android;S.browser_fallback_url=${encodeURIComponent(url)};end`;
  }
  return appLink('party', code);
}

/** Which app page each shared web route opens: an audiobook is a book in the apps. */
const SHARED_HOST: Record<string, string> = { title: 'title', album: 'album', book: 'book', listen: 'book' };

/**
 * A link made by the Share button (/title/ID?from=share, also album, book, listen) opened on a phone or
 * tablet goes to the app first, which knows the server from `s`; the page stays if the app isn't there.
 * Desktop browsers and ordinary visits (no `from=share`) are never sent anywhere.
 */
export function sharedAppLink(
  url: string,
  ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent,
  touchPoints: number = typeof navigator === 'undefined' ? 0 : navigator.maxTouchPoints ?? 0,
): string | null {
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  const m = /^\/(title|album|book|listen)\/([^/]+)\/?$/.exec(u.pathname);
  if (!m || u.searchParams.get('from') !== 'share' || !canOpenInApp(ua, touchPoints)) return null;
  const rest = `${SHARED_HOST[m[1]]}/${m[2]}?s=${encodeURIComponent(u.origin)}`;
  if (/Android/i.test(ua)) {
    return `intent://${rest}#Intent;scheme=tachyon;package=dev.tachyon.android;S.browser_fallback_url=${encodeURIComponent(url)};end`;
  }
  return `tachyon://${rest}`;
}
