import { describe, expect, it } from 'vitest';
import { chapterAt, partAt, totalMs } from './audiobook';
import type { ChapterDto, PartDto } from '../api/types';

const parts: PartDto[] = [0, 1, 2].map((i) => ({ index: i, title: null, durationMs: 1000, startMs: i * 1000, url: `/p/${i}`, mime: 'audio/mpeg' }));
const chapters: ChapterDto[] = [{ index: 0, title: 'One', startMs: 0, endMs: 1500 }, { index: 1, title: 'Two', startMs: 1500, endMs: null }];

describe('audiobook timeline', () => {
  it('finds the part and the offset in it', () => {
    expect(partAt(parts, 0)).toMatchObject({ part: { index: 0 }, offsetMs: 0 });
    expect(partAt(parts, 1999)).toMatchObject({ part: { index: 1 }, offsetMs: 999 });
    expect(partAt(parts, 9999)).toMatchObject({ part: { index: 2 } });
    expect(partAt([], 5)).toBeNull();
  });
  it('finds the chapter', () => {
    expect(chapterAt(chapters, 100)?.title).toBe('One');
    expect(chapterAt(chapters, 1500)?.title).toBe('Two');
    expect(chapterAt([], 1)).toBeNull();
  });
  it('totals', () => {
    expect(totalMs(parts, null)).toBe(3000);
    expect(totalMs([], 42)).toBe(42);
  });
});
