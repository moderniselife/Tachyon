/** Picking up where the viewer left off after the server restarted. A restart wipes the playing
 *  sessions, so a player that keeps asking for the old one gets nothing. The same decision, with the
 *  same numbers and words, is in every app (see "session_ended" in docs/api.md). */

/** Shown while the new session starts, in place of "Still starting". */
export const RESUME_NOTICE = 'Tachyon restarted, picking up where you left off';
/** After a restart warning, this long with nothing coming from the player means the session is gone. */
export const RESUME_SILENCE_MS = 10_000;
/** New sessions tried in a row (without a picture in between) before giving up. */
export const RESUME_MAX_TRIES = 4;
/** Wait before the n-th new session. */
export const RESUME_BACKOFF_MS = [0, 2_000, 5_000, 10_000];
export const RESUME_GIVE_UP = "Tachyon restarted and couldn't pick up where you left off. Go back and press play again.";

export type ResumeDecision =
  | { action: 'wait' }
  | { action: 'restart'; atMs: number; delayMs: number }
  | { action: 'give-up' };

export interface ResumeInput {
  /** The server said `session_ended` (410) for a playlist, segment or subtitle of this session. */
  endedByServer: boolean;
  /** A restart warning was shown during this play. */
  warned: boolean;
  /** How long nothing has come from the player (stalled, no new data). */
  silentMs: number;
  /** New sessions already tried since the last picture. */
  tries: number;
  positionMs: number;
}

export function decideResume(i: ResumeInput): ResumeDecision {
  const trigger = i.endedByServer || (i.warned && i.silentMs >= RESUME_SILENCE_MS);
  if (!trigger) return { action: 'wait' };
  if (i.tries >= RESUME_MAX_TRIES) return { action: 'give-up' };
  return { action: 'restart', atMs: Math.max(0, Math.round(i.positionMs)), delayMs: RESUME_BACKOFF_MS[Math.min(i.tries, RESUME_BACKOFF_MS.length - 1)] };
}
