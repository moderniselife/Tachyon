import { useEffect, useState } from 'react';
import type { PlaySession } from '../api/types';

/** How long a start has taken before the first and the second notice appear. */
export const SLOW_START_FIRST_MS = 5_000;
export const SLOW_START_SECOND_MS = 20_000;

/** The words for viewers, the same in every app. */
export const SLOW_START_FIRST = 'Still starting. This can take up to a minute on a slow connection.';
export const SLOW_START_SECOND =
  'Still working. Large 4K or HDR files take longer, and a slow connection makes it worse. You can keep waiting or go back.';

export type HeavyKind = '4k-hdr' | '4k' | 'hdr' | null;

/** Is the file being started a big one (4K, HDR or Dolby Vision)? */
export function heavyKind(s: { height?: number | null; width?: number | null; hdr?: string | null } | null | undefined): HeavyKind {
  if (!s) return null;
  const is4k = (s.height ?? 0) >= 2160 || (s.width ?? 0) >= 3800;
  const hdr = !!s.hdr && s.hdr.trim() !== '' && s.hdr.trim().toLowerCase() !== 'sdr';
  if (is4k && hdr) return '4k-hdr';
  return is4k ? '4k' : hdr ? 'hdr' : null;
}

/** The heaviness of a play session, from the stream and the version being played. */
export function sessionHeavy(s: PlaySession | null): HeavyKind {
  if (!s) return null;
  const v = s.versions?.find((x) => x.fileId === s.fileId);
  return heavyKind({ height: Math.max(s.video?.height ?? 0, v?.resolution ?? 0), width: s.video?.width, hdr: v?.hdr });
}

const HEAVY_LINE: Record<Exclude<HeavyKind, null>, string> = {
  '4k-hdr': 'This is a 4K HDR file, so it can take longer to start.',
  '4k': 'This is a 4K file, so it can take longer to start.',
  hdr: 'This is an HDR file, so it can take longer to start.',
};

/** Which message to show after `elapsedMs` of starting with nothing on screen (null: none yet). */
export function slowStartMessage(elapsedMs: number, heavy: HeavyKind = null): string | null {
  if (elapsedMs >= SLOW_START_SECOND_MS) return SLOW_START_SECOND;
  if (elapsedMs >= SLOW_START_FIRST_MS) return heavy ? `${HEAVY_LINE[heavy]} ${SLOW_START_FIRST}` : SLOW_START_FIRST;
  return null;
}

/** The notice to show while a video is starting. `starting` is true from the moment playback is
 *  asked for until the first picture; the notice goes the moment it turns false. Never blocks anything. */
export function useSlowStartNotice(starting: boolean, heavy: HeavyKind = null): string | null {
  const [stage, setStage] = useState(0);
  useEffect(() => {
    if (!starting) { setStage(0); return; }
    const a = window.setTimeout(() => setStage(1), SLOW_START_FIRST_MS);
    const b = window.setTimeout(() => setStage(2), SLOW_START_SECOND_MS);
    return () => { window.clearTimeout(a); window.clearTimeout(b); };
  }, [starting]);
  if (!starting || stage === 0) return null;
  return slowStartMessage(stage === 2 ? SLOW_START_SECOND_MS : SLOW_START_FIRST_MS, heavy);
}
