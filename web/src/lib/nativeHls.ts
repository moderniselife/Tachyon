/**
 * Whether to hand an HLS stream to the browser rather than hls.js. Safari's own HLS is the best
 * there is (and needed for AirPlay); an iPhone without Media Source can only do it that way.
 * Chrome now says it can play HLS too, but its player can't follow a playlist that changes its
 * init segment at a discontinuity (every programme and slate of a built-in channel): it showed
 * the dark blue backdrop and "couldn't parse". Everyone else gets hls.js.
 */
export function preferNativeHls(
  canPlayType: (type: string) => string,
  env: { userAgent: string; vendor: string; mediaSource: boolean } = {
    userAgent: typeof navigator === 'undefined' ? '' : navigator.userAgent,
    vendor: typeof navigator === 'undefined' ? '' : navigator.vendor,
    mediaSource: typeof window !== 'undefined' && ('MediaSource' in window || 'ManagedMediaSource' in window),
  },
): boolean {
  if (canPlayType('application/vnd.apple.mpegurl') === '') return false;
  if (!env.mediaSource) return true;
  const safari = env.vendor.startsWith('Apple') && !/CriOS|FxiOS|EdgiOS|Chrome|Chromium|Edg\//.test(env.userAgent);
  return safari;
}
