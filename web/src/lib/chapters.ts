import type { Chapter } from '../api/types';

/** The chapter playing at `ms`, or -1. */
export function chapterAt(chapters: Chapter[] | undefined, ms: number): number {
  if (!chapters?.length) return -1;
  for (let i = chapters.length - 1; i >= 0; i--) if (chapters[i].startMs <= ms) return i;
  return -1;
}

/** A chapter's name, numbered when it has none. */
export function chapterName(c: Chapter, i: number): string {
  return c.title?.trim() || `Chapter ${i + 1}`;
}

/** Tick positions (percent of the duration) for chapter starts, skipping the first at 0. */
export function chapterTicks(chapters: Chapter[] | undefined, durMs: number): number[] {
  if (!chapters?.length || durMs <= 0) return [];
  return chapters.map((c) => (c.startMs / durMs) * 100).filter((p) => p > 0.5 && p < 99.5);
}
