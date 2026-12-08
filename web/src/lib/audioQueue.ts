// Pure play-queue logic for the music player: who plays next, how a queue is edited, and the
// timing that makes consecutive tracks gapless. The player (musicPlayer.tsx) is a thin shell over this.

import type { Gapless } from '../api/types';

export type Repeat = 'off' | 'all' | 'one';

export interface QueueLike {
  id: string;
  continuesToNext?: boolean;
  gapless?: Gapless | null;
}

export interface QueueState<T extends QueueLike = QueueLike> {
  items: T[];
  index: number;
  repeat: Repeat;
}

export const emptyQueue = <T extends QueueLike>(): QueueState<T> => ({ items: [], index: -1, repeat: 'off' });

/**
 * The index that plays after `index`. `manual` is a user skip (repeat-one then still moves on);
 * otherwise the track ended by itself. null means the queue is over.
 */
export function nextIndex(len: number, index: number, repeat: Repeat, manual = false): number | null {
  if (len === 0 || index < 0) return null;
  if (repeat === 'one' && !manual) return index;
  if (index + 1 < len) return index + 1;
  return repeat === 'off' ? null : 0;
}

/** The previous index; wraps only when repeating the whole queue. */
export function prevIndex(len: number, index: number, repeat: Repeat): number | null {
  if (len === 0 || index < 0) return null;
  if (index > 0) return index - 1;
  return repeat === 'all' ? len - 1 : null;
}

/** What to preload while `index` plays (null when nothing follows, or the same track repeats). */
export function preloadIndex(len: number, index: number, repeat: Repeat): number | null {
  const n = nextIndex(len, index, repeat);
  return n === null || n === index ? null : n;
}

/** Back button: restart the track when it has played a few seconds, otherwise go to the previous one. */
export function prevAction(positionSec: number, len: number, index: number, repeat: Repeat): { restart: true } | { to: number } | null {
  if (positionSec > 3) return { restart: true };
  const p = prevIndex(len, index, repeat);
  if (p === null) return index >= 0 ? { restart: true } : null;
  return { to: p };
}

export function removeAt<T extends QueueLike>(q: QueueState<T>, at: number): QueueState<T> {
  if (at < 0 || at >= q.items.length) return q;
  const items = q.items.filter((_, i) => i !== at);
  let index = q.index;
  if (at < index) index -= 1;
  else if (at === index) index = Math.min(index, items.length - 1);
  return { ...q, items, index: items.length ? index : -1 };
}

/** Move an item; the playing track stays the playing track. */
export function moveItem<T extends QueueLike>(q: QueueState<T>, from: number, to: number): QueueState<T> {
  const n = q.items.length;
  if (from === to || from < 0 || to < 0 || from >= n || to >= n) return q;
  const items = q.items.slice();
  const [it] = items.splice(from, 1);
  items.splice(to, 0, it);
  let index = q.index;
  if (q.index === from) index = to;
  else if (from < q.index && to >= q.index) index -= 1;
  else if (from > q.index && to <= q.index) index += 1;
  return { ...q, items, index };
}

/** Insert right after the current track ("play next"). */
export function enqueueNext<T extends QueueLike>(q: QueueState<T>, add: T[]): QueueState<T> {
  const at = q.index < 0 ? 0 : q.index + 1;
  const items = q.items.slice();
  items.splice(at, 0, ...add);
  return { ...q, items, index: q.index < 0 ? 0 : q.index };
}

export function enqueueLast<T extends QueueLike>(q: QueueState<T>, add: T[]): QueueState<T> {
  return { ...q, items: [...q.items, ...add], index: q.index < 0 && add.length ? 0 : q.index };
}

/** Fisher-Yates over the tracks after the current one; the current track and what was played stay put. */
export function shuffleUpcoming<T extends QueueLike>(q: QueueState<T>, rng: () => number = Math.random): QueueState<T> {
  const head = q.items.slice(0, q.index + 1);
  const tail = q.items.slice(q.index + 1);
  for (let i = tail.length - 1; i > 0; i--) {
    const j = Math.floor(rng() * (i + 1));
    [tail[i], tail[j]] = [tail[j], tail[i]];
  }
  return { ...q, items: [...head, ...tail] };
}

export function cycleRepeat(r: Repeat): Repeat {
  return r === 'off' ? 'all' : r === 'all' ? 'one' : 'off';
}

// ---- gapless ------------------------------------------------------------------------------------

/** Seconds of encoder silence at the start of a track (LAME delay, iTunSMPB). */
export function gaplessStartSec(item: QueueLike): number {
  const g = item.gapless;
  if (!g || !g.encoderDelay || !g.sampleRate) return 0;
  return g.encoderDelay / g.sampleRate;
}

/** Seconds of encoder padding at the end of a track. */
export function gaplessPaddingSec(item: QueueLike): number {
  const g = item.gapless;
  if (!g || !g.encoderPadding || !g.sampleRate) return 0;
  return g.encoderPadding / g.sampleRate;
}

/**
 * How many seconds before the end of `item` the next element should start so the join is
 * seamless: the trailing padding is cut off and the timer is polled at ~50 ms, so the margin
 * covers one tick. Tracks that don't flow into the next one return null (wait for `ended`).
 */
export function switchLeadSec(item: QueueLike, next: QueueLike | undefined): number | null {
  if (!item.continuesToNext || !next) return null;
  return gaplessPaddingSec(item) + gaplessStartSec(next) + 0.06;
}

/** Whether the switch to the next element should happen now. */
export function shouldSwitch(item: QueueLike, next: QueueLike | undefined, positionSec: number, durationSec: number): boolean {
  const lead = switchLeadSec(item, next);
  if (lead === null || !Number.isFinite(durationSec) || durationSec <= 0) return false;
  return durationSec - positionSec <= lead;
}

/** Linear gain for ReplayGain (dB), capped at 1 because an <audio> element cannot amplify. */
export function replayGainVolume(trackGainDb: number | null | undefined, albumGainDb?: number | null, preferAlbum = false): number {
  const db = preferAlbum ? albumGainDb ?? trackGainDb : trackGainDb ?? albumGainDb;
  if (db == null || !Number.isFinite(db)) return 1;
  return Math.max(0, Math.min(1, 10 ** (db / 20)));
}

/** Which audio codecs the browser plays directly, for the queue request's profile. */
export function audioCodecsFor(canPlay: (type: string) => string): string[] {
  const t: [string, string][] = [
    ['mp3', 'audio/mpeg'],
    ['aac', 'audio/mp4; codecs="mp4a.40.2"'],
    ['flac', 'audio/flac'],
    ['opus', 'audio/ogg; codecs="opus"'],
    ['vorbis', 'audio/ogg; codecs="vorbis"'],
    ['wav', 'audio/wav'],
  ];
  const out = t.filter(([, m]) => canPlay(m) !== '').map(([n]) => n);
  if (out.includes('aac')) out.push('alac');
  return out.filter((c) => c !== 'alac');
}
