import { describe, expect, it } from 'vitest';
import { activeSkip } from './markers';

const m = { introStartMs: 12000, introEndMs: 95000, creditsStartMs: 1400000 };

describe('activeSkip', () => {
  it('offers skip intro inside the intro, a second early', () => {
    expect(activeSkip(m, 0, 1500000)).toBeNull();
    expect(activeSkip(m, 11000, 1500000)).toEqual({ kind: 'intro', toMs: 95000 });
    expect(activeSkip(m, 60000, 1500000)).toEqual({ kind: 'intro', toMs: 95000 });
    expect(activeSkip(m, 95000, 1500000)).toBeNull();
  });
  it('offers skip credits from the credits start, skipping to the end', () => {
    expect(activeSkip(m, 1399999, 1500000)).toBeNull();
    expect(activeSkip(m, 1400000, 1500000)).toEqual({ kind: 'credits', toMs: 1500000 });
    expect(activeSkip(m, 1499500, 1500000)).toBeNull();
  });
  it('copes with partial or missing markers', () => {
    expect(activeSkip(undefined, 5, 10)).toBeNull();
    expect(activeSkip({ creditsStartMs: 100 }, 5, 1000)).toBeNull();
    expect(activeSkip({ introStartMs: 1 }, 5, 1000)).toBeNull();
  });
});
