import { describe, expect, it } from 'vitest';
import { parseQuality, StallMeter } from './quality';

describe('quality', () => {
  it('starts on Auto and ignores what it does not know', () => {
    expect(parseQuality(null)).toBe('auto');
    expect(parseQuality('ultra')).toBe('auto');
    expect(parseQuality('medium')).toBe('medium');
  });

  it('counts only freezes long enough to be stalls, as running totals', () => {
    const m = new StallMeter();
    m.begin(1000);
    expect(m.end(1800)).toBe(false);
    m.begin(5000);
    expect(m.end(9000)).toBe(true);
    expect(m.totals(10_000)).toEqual({ stalls: 1, bufferingMs: 4000 });
  });

  it('a stall still going on counts once it is long', () => {
    const m = new StallMeter();
    m.begin(0);
    expect(m.totals(500)).toEqual({ stalls: 0, bufferingMs: 0 });
    expect(m.totals(12_000)).toEqual({ stalls: 1, bufferingMs: 12_000 });
  });
});

import { bufferAheadMs, lineEstimateKbps } from './quality';
describe('line and buffer', () => {
  it('reads the player\'s own estimate', () => {
    expect(lineEstimateKbps({ bandwidthEstimate: 5_000_000 })).toBe(5000);
  });
  it('measures the buffer ahead of the playhead', () => {
    const buffered = { length: 1, start: () => 0, end: () => 14 } as unknown as TimeRanges;
    expect(bufferAheadMs({ currentTime: 10, buffered })).toBe(4000);
    expect(bufferAheadMs({ currentTime: 20, buffered })).toBe(0);
  });
});
