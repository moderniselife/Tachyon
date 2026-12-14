import { describe, expect, it } from 'vitest';
import { fmtAgo, fmtDuration, fmtSubscribers, fmtViews } from './youtube';
import { resolvePins, YOUTUBE_PIN } from '../lib/navPins';

describe('youtube formatting', () => {
  it('formats lengths like YouTube', () => {
    expect(fmtDuration(635)).toBe('10:35');
    expect(fmtDuration(59)).toBe('0:59');
    expect(fmtDuration(3725)).toBe('1:02:05');
    expect(fmtDuration(null)).toBe('');
  });
  it('shortens counts', () => {
    expect(fmtViews(950)).toBe('950 views');
    expect(fmtViews(1)).toBe('1 view');
    expect(fmtViews(12_300)).toBe('12K views');
    expect(fmtViews(1_520_000)).toBe('1.5M views');
    expect(fmtSubscribers(2_100_000)).toBe('2.1M subscribers');
  });
  it('says how long ago', () => {
    const now = 1_700_000_000_000;
    expect(fmtAgo(now / 1000 - 90, now)).toBe('1 minute ago');
    expect(fmtAgo(now / 1000 - 3 * 86400, now)).toBe('3 days ago');
    expect(fmtAgo(undefined, now)).toBe('');
  });
  it('pins YouTube only while it is on', () => {
    expect(resolvePins(null, [], false, true)).toEqual([YOUTUBE_PIN]);
    expect(resolvePins([YOUTUBE_PIN], [], false, false)).toEqual([]);
  });
});
