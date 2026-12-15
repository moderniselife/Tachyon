/** Links that open the Tachyon Android app from a web page (the app handles tachyon://party/CODE and tachyon://live/ID). */
export function androidAppLink(kind: 'party' | 'live', id: string): string {
  return `tachyon://${kind}/${encodeURIComponent(id)}`;
}

/** The "Open in app" button is for Android browsers only: nowhere else has the app that handles the link. */
export function canOpenInAndroidApp(ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent): boolean {
  return /Android/i.test(ua);
}
