/** How reliably a live channel starts: 0 (never) to 1 (always), from plays and checks. */
export interface ChannelHealth {
  score: number;
  samples: number;
  label: string;
}

/** Green above 90%, red at 10% or below, through amber in between. */
export function healthColour(score: number): string {
  const s = Math.max(0, Math.min(1, score));
  // stretch 10%–90% across red → amber → green
  const t = Math.max(0, Math.min(1, (s - 0.1) / 0.8));
  return `hsl(${Math.round(t * 120)} 72% 52%)`;
}

/** Where the score sits on the red → green bar, 0 to 1 (10% and below at the red end, 90% and
 * above at the green end). */
export function healthPosition(score: number): number {
  return Math.max(0, Math.min(1, (score - 0.1) / 0.8));
}

/** Words for a screen reader and a tooltip ("Usually works · 82% of starts"). */
export function healthText(h: ChannelHealth): string {
  return `${h.label} · ${Math.round(h.score * 100)}% of starts`;
}
