import { describe, expect, it } from 'vitest';
import { levelFactor } from './loudness';

describe('levelFactor', () => {
  it('turns loud titles down', () => expect(levelFactor({ integratedLufs: -14, truePeakDb: -0.5, gainDb: -6 }, true)).toBeCloseTo(0.501, 3));
  it('leaves quiet titles and the off switch alone', () => {
    expect(levelFactor({ integratedLufs: -26, truePeakDb: -8, gainDb: 6 }, true)).toBe(1);
    expect(levelFactor({ integratedLufs: -14, truePeakDb: -0.5, gainDb: -6 }, false)).toBe(1);
    expect(levelFactor(undefined, true)).toBe(1);
  });
});
