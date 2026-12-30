// Picture quality of a play: the person's choice (remembered on this device) and the stalls the
// player reports so the server can judge, over the whole path, whether the original can be kept.
import type { QualityLevel, QualitySetting } from '../api/types';

const KEY = 'tachyon.quality';
const SETTINGS: QualitySetting[] = ['auto', 'original', 'high', 'medium', 'low'];

export function parseQuality(v: string | null | undefined): QualitySetting {
  return SETTINGS.includes(v as QualitySetting) ? (v as QualitySetting) : 'auto';
}

/** What this device plays at: Auto (the original, lowered by the server only if it can't be kept up) until chosen. */
export function loadQuality(): QualitySetting {
  try {
    return parseQuality(window.localStorage.getItem(KEY));
  } catch {
    return 'auto';
  }
}

export function saveQuality(q: QualitySetting): void {
  try {
    window.localStorage.setItem(KEY, q);
  } catch {
    /* private mode: the choice lasts until the page closes */
  }
}

/** A freeze shorter than this is a hiccup, not a stall. */
export const STALL_MIN_MS = 1500;

/** Running totals of the stalls in one play session (the server wants totals, not events). */
export class StallMeter {
  stalls = 0;
  bufferingMs = 0;
  private since: number | null = null;

  begin(now: number): void {
    if (this.since === null) this.since = now;
  }

  /** Playback paused or the stream restarted: a freeze in progress isn't a stall. */
  cancel(): void {
    this.since = null;
  }

  /** The picture moves again. True when this was a stall (long enough to count). */
  end(now: number): boolean {
    if (this.since === null) return false;
    const ms = now - this.since;
    this.since = null;
    if (ms < STALL_MIN_MS) return false;
    this.stalls += 1;
    this.bufferingMs += ms;
    return true;
  }

  /** Totals including a stall that is still going on (it counts as one once it is long). */
  totals(now: number): { stalls: number; bufferingMs: number } {
    if (this.since === null) return { stalls: this.stalls, bufferingMs: Math.round(this.bufferingMs) };
    const ms = now - this.since;
    return ms >= STALL_MIN_MS
      ? { stalls: this.stalls + 1, bufferingMs: Math.round(this.bufferingMs + ms) }
      : { stalls: this.stalls, bufferingMs: Math.round(this.bufferingMs) };
  }
}

/** The player's own line estimate (kbit/s): hls.js measures it from the segments it fetched; else the browser's. */
export function lineEstimateKbps(hls: { bandwidthEstimate?: number } | null): number | undefined {
  const bps = hls?.bandwidthEstimate;
  if (bps && bps > 0 && Number.isFinite(bps)) return Math.round(bps / 1000);
  const conn = (typeof navigator !== 'undefined' ? (navigator as unknown as { connection?: { downlink?: number } }).connection : undefined);
  return conn?.downlink && conn.downlink > 0 ? Math.round(conn.downlink * 1000) : undefined;
}

/** Milliseconds of picture buffered ahead of the playhead. */
export function bufferAheadMs(v: { currentTime: number; buffered: TimeRanges } | null): number | undefined {
  if (!v) return undefined;
  const t = v.currentTime;
  for (let i = 0; i < v.buffered.length; i++) {
    if (v.buffered.start(i) <= t + 0.25 && v.buffered.end(i) >= t) return Math.max(0, Math.round((v.buffered.end(i) - t) * 1000));
  }
  return 0;
}

export const LEVEL_NAMES: Record<QualityLevel, string> = { original: 'Original', high: 'High', medium: 'Medium', low: 'Low' };
