import type { Markers } from '../api/types';

export type SkipKind = 'intro' | 'credits';

/**
 * The earliest a credits roll can plausibly start (docs/api.md, "Markers"): 40 minutes or longer,
 * the last quarter and at most 15 minutes from the end; shorter, the last fifth and at most
 * 5 minutes from the end.
 */
export function earliestCreditsMs(durMs: number): number {
  return durMs >= 40 * 60_000
    ? Math.max(Math.floor((durMs * 3) / 4), durMs - 15 * 60_000)
    : Math.max(Math.floor((durMs * 4) / 5), durMs - 5 * 60_000);
}

/** A credits marker the length allows; an unknown length can't be checked and passes. */
export function creditsPlausible(creditsMs: number, durMs: number): boolean {
  return durMs <= 0 || (creditsMs >= earliestCreditsMs(durMs) && creditsMs < durMs);
}

/** Which skip button to offer at `posMs`, if any. The credits button wins when both apply. */
export function activeSkip(m: Markers | undefined, posMs: number, durMs: number): { kind: SkipKind; toMs: number } | null {
  if (!m) return null;
  if (m.creditsStartMs !== undefined && creditsPlausible(m.creditsStartMs, durMs) && posMs >= m.creditsStartMs && durMs > 0 && posMs < durMs - 1000) {
    return { kind: 'credits', toMs: durMs };
  }
  if (m.introStartMs !== undefined && m.introEndMs !== undefined && posMs >= m.introStartMs - 1000 && posMs < m.introEndMs - 500) {
    return { kind: 'intro', toMs: m.introEndMs };
  }
  return null;
}
