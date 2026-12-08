import type { ChapterDto, PartDto } from '../api/types';

/** The part that contains `ms` on the audiobook's timeline, and the offset into it. */
export function partAt(parts: PartDto[], ms: number): { part: PartDto; offsetMs: number } | null {
  if (parts.length === 0) return null;
  let found = parts[0];
  for (const p of parts) {
    if (p.startMs <= ms) found = p;
    else break;
  }
  return { part: found, offsetMs: Math.max(0, ms - found.startMs) };
}

export function chapterAt(chapters: ChapterDto[], ms: number): ChapterDto | null {
  let found: ChapterDto | null = null;
  for (const c of chapters) {
    if (c.startMs <= ms) found = c;
    else break;
  }
  return found;
}

export function totalMs(parts: PartDto[], fallback: number | null): number {
  const last = parts[parts.length - 1];
  if (last && last.durationMs != null) return last.startMs + last.durationMs;
  return fallback ?? 0;
}
