import { describe, expect, it } from 'vitest';
import { DOWNLOAD_BUDGET_MS, ENOUGH_MBPS, MAX_READS, mbpsOf, moreReads } from './connection';

describe('the connection test budget', () => {
  it('measures a speed from bytes and time', () => {
    expect(mbpsOf(1_000_000, 1000)).toBeCloseTo(8);
    expect(mbpsOf(0, 1000)).toBe(0);
    expect(mbpsOf(1000, 0)).toBe(0);
  });

  it('stops reading when the link is fast, the time is up or enough was read', () => {
    expect(moreReads(1, 500, 10)).toBe(true);
    // a fast link is measured after one read
    expect(moreReads(1, 100, ENOUGH_MBPS + 1)).toBe(false);
    // a slow link is not read for minutes: the budget ends it
    expect(moreReads(1, DOWNLOAD_BUDGET_MS, 1)).toBe(false);
    expect(moreReads(MAX_READS, 100, 1)).toBe(false);
  });
});
