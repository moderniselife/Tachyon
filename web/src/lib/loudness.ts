import type { Loudness } from '../api/types';

/** The volume factor (0..1) that levels a title: loud titles are turned down, quiet ones left
 *  alone (turning up would need WebAudio). */
export function levelFactor(l: Loudness | undefined, on: boolean): number {
  if (!on || !l || !(l.gainDb < 0)) return 1;
  return Math.max(0.05, Math.min(1, 10 ** (l.gainDb / 20)));
}
