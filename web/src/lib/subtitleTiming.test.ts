import { describe, expect, it } from 'vitest';
import { nudge, timingLabel } from './subtitleTiming';

describe('subtitle timing', () => {
  it('reads plainly', () => {
    expect(timingLabel(0)).toBe('In sync');
    expect(timingLabel(250)).toBe('0.25 s later');
    expect(timingLabel(-1000)).toBe('1 s earlier');
    expect(timingLabel(1500)).toBe('1.5 s later');
  });
  it('moves within a minute, and 0 resets', () => {
    expect(nudge(0, 250)).toBe(250);
    expect(nudge(250, -500)).toBe(-250);
    expect(nudge(59_900, 250)).toBe(60_000);
    expect(nudge(1234, 0)).toBe(0);
  });
});
