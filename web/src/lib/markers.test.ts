import { describe, expect, it } from 'vitest';
import { activeSkip, creditsPlausible } from './markers';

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

describe('a credits marker far from the end', () => {
  it('is ignored: South Park S28E04, 22:18 long, marker at 15:41', () => {
    expect(activeSkip({ creditsStartMs: 941232 }, 1000000, 1338048)).toBeNull();
    expect(activeSkip({ creditsStartMs: 1290000 }, 1300000, 1338048)).toEqual({ kind: 'credits', toMs: 1338048 });
  });
  it('follows the rule for films, long episodes, cartoons and unknown lengths', () => {
    expect(creditsPlausible(6480000, 7200000)).toBe(true);
    expect(creditsPlausible(3600000, 7200000)).toBe(false);
    expect(creditsPlausible(5000000, 6000000)).toBe(true); // a 16 minute film roll
    expect(creditsPlausible(900000, 2955000)).toBe(false);
    expect(creditsPlausible(2220000, 2700000)).toBe(true);
    expect(creditsPlausible(1900000, 2700000)).toBe(false);
    expect(creditsPlausible(540000, 600000)).toBe(true);
    expect(creditsPlausible(300000, 600000)).toBe(false);
    expect(creditsPlausible(5, 0)).toBe(true);
  });
});
