/** Subtitle timing: how far the player's Earlier/Later move them, and how an offset reads. */
export const SUB_STEP_MS = 250;
export const SUB_MAX_MS = 60_000;

/** "In sync", "0.75 s later", "1 s earlier". */
export function timingLabel(ms: number): string {
  if (ms === 0) return 'In sync';
  const n = String(Number((Math.abs(ms) / 1000).toFixed(2)));
  return ms > 0 ? `${n} s later` : `${n} s earlier`;
}

export function nudge(current: number, by: number): number {
  if (by === 0) return 0;
  return Math.max(-SUB_MAX_MS, Math.min(SUB_MAX_MS, current + by));
}

const applied = new WeakMap<TextTrack, number>();

/**
 * Moves every cue of the video's text tracks so they show `ms` later (negative: earlier).
 * Remembers what each track already has, so calling it again only moves by the difference;
 * a reloaded track starts again from its file's own times.
 */
export function applyTiming(video: HTMLVideoElement, ms: number) {
  for (let i = 0; i < video.textTracks.length; i++) {
    const tt = video.textTracks[i];
    const cues = tt.cues;
    if (!cues || cues.length === 0) continue;
    const d = (ms - (applied.get(tt) ?? 0)) / 1000;
    if (d === 0) continue;
    for (let c = 0; c < cues.length; c++) {
      const cue = cues[c];
      cue.startTime = Math.max(0, cue.startTime + d);
      cue.endTime = Math.max(0, cue.endTime + d);
    }
    applied.set(tt, ms);
  }
}

/**
 * Shows the subtitle track `chosen` (the server's track index, null for none) and turns every other text track off,
 * including any the browser switched on by itself. Tracks are matched through their <track data-sub="index"> element.
 */
export function syncSubtitleTracks(video: HTMLVideoElement, chosen: number | null) {
  const mine = new Set<TextTrack>();
  video.querySelectorAll<HTMLTrackElement>('track[data-sub]').forEach((el) => {
    const tt = el.track;
    if (!tt) return;
    mine.add(tt);
    const want = chosen !== null && Number(el.dataset.sub) === chosen ? 'showing' : 'disabled';
    if (tt.mode !== want) tt.mode = want;
  });
  for (let i = 0; i < video.textTracks.length; i++) {
    const tt = video.textTracks[i];
    if (!mine.has(tt) && tt.mode === 'showing') tt.mode = 'disabled';
  }
}
