/** What a player in a watch party should do after hearing from the party. */
export interface PartyView {
  titleId: string;
  playing: boolean;
  positionNowMs: number;
  version: number;
}
export interface LocalView {
  titleId: string;
  positionMs: number;
  paused: boolean;
}
export interface PartyStep {
  /** Open this title instead (the party moved on). */
  open?: string;
  /** This player moved on (next episode) and should tell the party. */
  announce?: boolean;
  seekMs?: number;
  play?: boolean;
}

/** Far enough apart to jump after someone pressed something, and while just drifting. */
export const JUMP_AFTER_COMMAND_MS = 1000;
export const JUMP_WHILE_DRIFTING_MS = 3000;

/**
 * @param lastVersion the party's version this player last acted on (null: just joined)
 * @param partyTitleBefore the title the party was on when this player last heard from it
 * @param halfTripMs half the beat's round trip: the party's picture moved on that much since
 */
export function partyStep(p: PartyView, me: LocalView, lastVersion: number | null, partyTitleBefore: string | null, halfTripMs = 0): PartyStep {
  if (p.titleId !== me.titleId) {
    // the party hasn't moved since we left it on our way to the next episode: we're the news
    if (partyTitleBefore === p.titleId && lastVersion === p.version) return { announce: true };
    return { open: p.titleId };
  }
  const target = p.positionNowMs + (p.playing ? halfTripMs : 0);
  const drift = Math.abs(me.positionMs - target);
  const fresh = lastVersion === null || p.version !== lastVersion;
  const out: PartyStep = {};
  if (fresh ? drift > JUMP_AFTER_COMMAND_MS : p.playing && drift > JUMP_WHILE_DRIFTING_MS) out.seekMs = target;
  if (me.paused === p.playing) out.play = p.playing;
  return out;
}
