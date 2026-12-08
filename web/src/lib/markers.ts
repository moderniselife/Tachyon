import type { Markers } from '../api/types';

export type SkipKind = 'intro' | 'credits';

/** Which skip button to offer at `posMs`, if any. The credits button wins when both apply. */
export function activeSkip(m: Markers | undefined, posMs: number, durMs: number): { kind: SkipKind; toMs: number } | null {
  if (!m) return null;
  if (m.creditsStartMs !== undefined && posMs >= m.creditsStartMs && durMs > 0 && posMs < durMs - 1000) {
    return { kind: 'credits', toMs: durMs };
  }
  if (m.introStartMs !== undefined && m.introEndMs !== undefined && posMs >= m.introStartMs - 1000 && posMs < m.introEndMs - 500) {
    return { kind: 'intro', toMs: m.introEndMs };
  }
  return null;
}
