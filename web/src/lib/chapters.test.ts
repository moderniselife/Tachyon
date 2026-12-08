import { describe, expect, it } from 'vitest';
import { chapterAt, chapterName, chapterTicks } from './chapters';

const ch = [{ startMs: 0, endMs: 90_000, title: 'Opening' }, { startMs: 90_000, endMs: 600_000, title: null }, { startMs: 600_000, endMs: 1_000_000, title: 'Ending' }];

describe('chapters', () => {
  it('finds the chapter playing', () => {
    expect(chapterAt(ch, 0)).toBe(0);
    expect(chapterAt(ch, 300_000)).toBe(1);
    expect(chapterAt(ch, 999_000)).toBe(2);
    expect(chapterAt([], 5)).toBe(-1);
  });
  it('names untitled chapters', () => expect(chapterName(ch[1], 1)).toBe('Chapter 2'));
  it('places ticks', () => expect(chapterTicks(ch, 1_000_000)).toEqual([9, 60]));
});
