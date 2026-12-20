/**
 * What to do when someone pressed play after a pause and nothing starts. After a long pause the player's
 * connections to the server can be dead without it knowing (Wi-Fi sleeps, a router forgets an idle
 * connection), and it can wait for them for half a minute; pausing and playing again used to be the cure.
 * So: five seconds without moving, ask the player to load again from here; twelve, open the stream again.
 */
export type ResumeAction = 'wait' | 'nudge' | 'reopen';

export const NUDGE_AFTER_S = 5;
export const REOPEN_AFTER_S = 12;

/** `elapsed` seconds since play was pressed; `moved` the picture has moved on; `nudged` the player was already asked. */
export function nextResumeAction(elapsed: number, moved: boolean, nudged: boolean): ResumeAction {
  if (moved) return 'wait';
  if (elapsed >= REOPEN_AFTER_S) return 'reopen';
  if (elapsed >= NUDGE_AFTER_S && !nudged) return 'nudge';
  return 'wait';
}
