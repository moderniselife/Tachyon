/**
 * How dark the layer over artwork must be for white text on it to stay readable (WCAG 4.5:1), the
 * same rule as the Android and Apple TV apps. White text needs the light behind it at or under
 * ~0.16 relative luminance; a layer of opacity `a` over art of luminance `L` leaves `L·(1−a)`.
 */
export const SCRIM_MIN = 0.35;
export const SCRIM_MAX = 0.88;
const TARGET = 0.16;

export function scrimFor(luminance: number): number {
  if (luminance <= TARGET) return SCRIM_MIN;
  return Math.min(SCRIM_MAX, Math.max(SCRIM_MIN, 1 - TARGET / luminance));
}

/** Relative luminance (sRGB, WCAG) of one pixel, channels 0..255. */
export function luminance(r: number, g: number, b: number): number {
  const ch = (v: number) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b);
}

/** The brightest of the average and the 75th percentile: a bright patch under text counts. */
export function brightness(values: number[]): number {
  if (values.length === 0) return 0;
  const s = [...values].sort((a, b) => a - b);
  return Math.max(s.reduce((a, b) => a + b, 0) / s.length, s[Math.floor((s.length * 3) / 4)]);
}

/** The layer for a loaded image, from a 24-pixel copy; the darkest when it can't be read. */
export function scrimForImage(img: HTMLImageElement): number {
  try {
    const c = document.createElement('canvas');
    c.width = 24;
    c.height = Math.max(1, Math.round((24 * img.naturalHeight) / Math.max(1, img.naturalWidth)));
    const ctx = c.getContext('2d', { willReadFrequently: true });
    if (!ctx) return SCRIM_MAX;
    ctx.drawImage(img, 0, 0, c.width, c.height);
    const d = ctx.getImageData(0, 0, c.width, c.height).data;
    const ls: number[] = [];
    for (let i = 0; i < d.length; i += 4) ls.push(luminance(d[i], d[i + 1], d[i + 2]));
    return scrimFor(brightness(ls));
  } catch {
    return SCRIM_MAX;
  }
}
