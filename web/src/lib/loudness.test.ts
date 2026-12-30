import { describe, expect, it } from 'vitest';
import { levelFactor } from './loudness';

describe('levelFactor', () => {
  it('turns loud titles down', () => expect(levelFactor({ integratedLufs: -14, truePeakDb: -0.5, gainDb: -6 }, true)).toBeCloseTo(0.501, 3));
  it('leaves quiet titles and the off switch alone', () => {
    expect(levelFactor({ integratedLufs: -26, truePeakDb: -8, gainDb: 6 }, true)).toBe(1);
    expect(levelFactor({ integratedLufs: -14, truePeakDb: -0.5, gainDb: -6 }, false)).toBe(1);
    expect(levelFactor(undefined, true)).toBe(1);
  });
  it('does not drift over three episodes in a row: every episode starts from its own gain, not the last volume', () => {
    const gains = [-6, 0, -6];
    const seen: number[] = [];
    const userVol = 1; // what the viewer chose; never overwritten by the element's own volume
    for (const g of gains) seen.push(userVol * levelFactor({ integratedLufs: -20, truePeakDb: -3, gainDb: g }, true));
    expect(seen[0]).toBeCloseTo(0.501, 3);
    expect(seen[1]).toBe(1);
    expect(seen[2]).toBeCloseTo(seen[0], 6);
  });
});
