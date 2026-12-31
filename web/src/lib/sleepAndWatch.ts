import { readStore, writeStore } from './storage';

/** What a person can pick for the player's sleep timer (same list in every app). */
export type SleepChoice = 'off' | 'end' | 15 | 30 | 45 | 60 | 90;
export const SLEEP_CHOICES: SleepChoice[] = ['off', 'end', 15, 30, 45, 60, 90];

export function sleepChoiceLabel(c: SleepChoice, film = false): string {
  if (c === 'off') return 'Off';
  if (c === 'end') return film ? 'When it ends' : 'After this episode';
  return `${c} minutes`;
}

/**
 * The sleep timer of one play (it is dropped when the player is closed). "After this episode" fires when the
 * current episode or film ends; minutes fire that long after they were picked, whatever is playing.
 */
export class SleepTimer {
  choice: SleepChoice = 'off';
  private setAt = 0;
  constructor(private now: () => number = Date.now) {}

  set(c: SleepChoice): void {
    this.choice = c;
    this.setAt = this.now();
  }
  clear(): void {
    this.choice = 'off';
  }
  /** A timed choice has run out. */
  due(): boolean {
    return typeof this.choice === 'number' && this.now() - this.setAt >= this.choice * 60_000;
  }
  /** The episode or film just ended: "After this episode" and a spent timer both mean stop here. */
  stopsAtEnd(): boolean {
    return this.choice === 'end' || this.due();
  }
  minutesLeft(): number | null {
    return typeof this.choice === 'number' ? Math.max(0, Math.ceil((this.choice * 60_000 - (this.now() - this.setAt)) / 60_000)) : null;
  }
  label(): string | null {
    if (this.choice === 'off') return null;
    if (this.choice === 'end') return 'Sleep: end of episode';
    return `Sleep: ${this.minutesLeft()} min`;
  }
}

export const STILL_DEFAULT = 3;
export const STILL_CHOICES = [2, 3, 4, 5, 6, 8, 10, 12];
/** Seconds to wait for an answer to "Are you still watching?" */
export const STILL_ANSWER_SECS = 60;

export function validStillLimit(n: number): number {
  return STILL_CHOICES.includes(n) ? n : STILL_DEFAULT;
}

/**
 * "Are you still watching?": counts episodes that started by themselves in a row. Any press or touch in the
 * player starts the count again. After `limit` of them the next one waits for an answer instead of starting.
 */
export class StillWatching {
  autoplayed = 0;
  constructor(public enabled = true, public limit = STILL_DEFAULT) {}
  interact(): void {
    this.autoplayed = 0;
  }
  shouldAsk(): boolean {
    return this.enabled && this.autoplayed >= Math.max(1, this.limit);
  }
  autoplayStarted(): void {
    this.autoplayed += 1;
  }
}

/**
 * The native player (Xbox app) draws the picture itself and tells the page only where it is: a pause or play, or
 * a jump away from where the picture should be by now, means somebody used the remote.
 */
export function looksLikeHostInteraction(
  prev: { positionMs: number; paused: boolean; at: number } | null,
  now: { positionMs: number; paused: boolean },
  at: number,
): boolean {
  if (!prev) return false;
  if (prev.paused !== now.paused) return true;
  const expected = prev.positionMs + (prev.paused ? 0 : at - prev.at);
  return Math.abs(now.positionMs - expected) > 5000;
}

/** The two things that live as long as the player does, shared by the episodes it plays one after another. */
export const sleepTimer = new SleepTimer();
export const stillWatching = new StillWatching();
export function resetWatchGuard(): void {
  sleepTimer.clear();
  stillWatching.interact();
}

const ASK_KEY = 'tachyon.stillwatching';
const LIMIT_KEY = 'tachyon.stillwatching.n';
export function loadStillSettings(): { ask: boolean; limit: number } {
  return { ask: readStore(ASK_KEY) !== 'off', limit: validStillLimit(Number(readStore(LIMIT_KEY))) };
}
export function saveStillAsk(on: boolean): void {
  writeStore(ASK_KEY, on ? null : 'off');
}
export function saveStillLimit(n: number): void {
  writeStore(LIMIT_KEY, n === STILL_DEFAULT ? null : String(validStillLimit(n)));
}
