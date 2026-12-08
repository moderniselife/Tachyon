import { describe, expect, it } from 'vitest';
import { locateTile, sheetUrl } from './trickplay';
import type { TrickplayManifest } from '../api/types';

const m: TrickplayManifest = { intervalMs: 10000, tileWidth: 160, tileHeight: 90, columns: 10, rows: 10, thumbCount: 240, sheetCount: 3, sheetUrl: '/api/v1/titles/7/trickplay/{n}.jpg' };

describe('locateTile', () => {
  it('maps time to sheet and offset like the server', () => {
    expect(locateTile(m, 0)).toEqual({ sheet: 0, x: 0, y: 0 });
    expect(locateTile(m, 9999)).toEqual({ sheet: 0, x: 0, y: 0 });
    expect(locateTile(m, 10000)).toEqual({ sheet: 0, x: 160, y: 0 });
    expect(locateTile(m, 100000)).toEqual({ sheet: 0, x: 0, y: 90 });
    expect(locateTile(m, 990000)).toEqual({ sheet: 0, x: 1440, y: 810 });
    expect(locateTile(m, 1000000)).toEqual({ sheet: 1, x: 0, y: 0 });
  });
  it('clamps to the last thumbnail', () => {
    expect(locateTile(m, 99 * 3600 * 1000)).toEqual({ sheet: 2, x: 1440, y: 270 });
    expect(locateTile(m, -5)).toEqual({ sheet: 0, x: 0, y: 0 });
  });
  it('fills in the sheet number', () => {
    expect(sheetUrl(m, 2)).toBe('/api/v1/titles/7/trickplay/2.jpg');
  });
});
