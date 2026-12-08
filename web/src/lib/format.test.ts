import { describe, expect, it } from 'vitest';
import { badgeLabel, fmtBytes, fmtClock, fmtDuration, fmtLeft, fmtRemaining, fmtSeconds, seasonNumberOf, yearRange } from './format';

describe('formatters', () => {
  it('formats clocks', () => {
    expect(fmtClock(362000)).toBe('6:02');
    expect(fmtClock(3725000)).toBe('1:02:05');
    expect(fmtClock(-5)).toBe('0:00');
    expect(fmtRemaining(1078000)).toBe('−17:58');
  });
  it('formats durations and time left', () => {
    expect(fmtDuration(22 * 60000)).toBe('22 min');
    expect(fmtDuration(131 * 60000)).toBe('2h 11m');
    expect(fmtDuration(null)).toBe('');
    expect(fmtLeft(26 * 60000, 12 * 60000)).toBe('14 min left');
    expect(fmtLeft(60000, 59000)).toBe('under a minute left');
    expect(fmtLeft(60000, 60000)).toBe('');
  });
  it('formats start times and bytes', () => {
    expect(fmtSeconds(140)).toBe('0.14 s');
    expect(fmtSeconds(100, 1)).toBe('0.1 s');
    expect(fmtBytes(2.31e15)).toBe('2.31 PB');
    expect(fmtBytes(512)).toBe('512 B');
  });
  it('labels badges and seasons', () => {
    expect(badgeLabel('binge-ready')).toBe('Binge Ready');
    expect(badgeLabel(null)).toBeNull();
    const card = { title: 'Season 4' } as never;
    expect(seasonNumberOf(card, 0)).toBe(4);
    expect(seasonNumberOf({ title: 'Specials' } as never, 2)).toBe(3);
    expect(yearRange('2005-01-01T00:00:00Z', '2013-12-31T00:00:00Z', 2005)).toBe('2005–2013');
  });
});
