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
