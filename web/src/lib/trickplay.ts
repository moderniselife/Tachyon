import type { TrickplayManifest } from '../api/types';

export interface TileLocation {
  sheet: number;
  x: number;
  y: number;
}

/** Which tile of which sheet shows `ms` (the thumbnail at or before it; past the end: the last). Mirrors the server. */
export function locateTile(m: TrickplayManifest, ms: number): TileLocation {
  const perSheet = m.columns * m.rows;
  const idx = Math.min(Math.max(0, Math.floor(ms / m.intervalMs)), Math.max(0, m.thumbCount - 1));
  const within = idx % perSheet;
  return { sheet: Math.floor(idx / perSheet), x: (within % m.columns) * m.tileWidth, y: Math.floor(within / m.columns) * m.tileHeight };
}

export function sheetUrl(m: TrickplayManifest, sheet: number): string {
  return m.sheetUrl.replace('{n}', String(sheet));
}
