import type { PlaySession, PlayTrack } from '../api/types';
import { fmtBitrate, fmtCodec, fmtResolution } from './format';
import { modeLabel } from './playback';

/** Averages what the player downloaded over the last few seconds (bytes and the time each piece took). */
export class ThroughputMeter {
  private pieces: { at: number; bytes: number; ms: number }[] = [];
  constructor(private readonly windowMs = 10_000) {}

  add(bytes: number, loadMs: number, now: number): void {
    if (!(bytes > 0) || !(loadMs > 0)) return;
    this.pieces.push({ at: now, bytes, ms: loadMs });
    this.trim(now);
  }

  /** Bits per second while downloading (bytes over the time spent downloading), or null before anything arrived. */
  bitsPerSecond(now: number): number | null {
    this.trim(now);
    let bytes = 0;
    let ms = 0;
    for (const p of this.pieces) {
      bytes += p.bytes;
      ms += p.ms;
    }
    return ms > 0 ? (bytes * 8 * 1000) / ms : null;
  }

  reset(): void {
    this.pieces = [];
  }

  private trim(now: number): void {
    while (this.pieces.length > 0 && now - this.pieces[0].at > this.windowMs) this.pieces.shift();
  }
}

/** Seconds of video already loaded ahead of the playhead. */
export function bufferAheadSeconds(ranges: { start: number; end: number }[], at: number): number {
  for (const r of ranges) {
    if (at >= r.start - 0.25 && at <= r.end) return Math.max(0, r.end - at);
  }
  return 0;
}

/** `12.4 Mbps`, `850 kbps`, or a dash when unknown. */
export function fmtRate(bitsPerSecond: number | null | undefined): string {
  if (bitsPerSecond == null || !(bitsPerSecond > 0)) return '–';
  return fmtBitrate(bitsPerSecond / 1000);
}

/** Tracks the player counts as stalled: the time spent waiting for data after playback had started. */
export class StallCounter {
  count = 0;
  totalMs = 0;
  private since: number | null = null;

  begin(now: number): void {
    if (this.since === null) {
      this.since = now;
      this.count++;
    }
  }

  end(now: number): void {
    if (this.since !== null) {
      this.totalMs += now - this.since;
      this.since = null;
    }
  }

  /** Time stalled so far, counting a stall that is still going on. */
  totalAt(now: number): number {
    return this.totalMs + (this.since !== null ? now - this.since : 0);
  }

  reset(): void {
    this.count = 0;
    this.totalMs = 0;
    this.since = null;
  }
}

export type StatRow = [label: string, value: string];
export interface StatSection {
  title: string;
  rows: StatRow[];
}

/** What the player measures live (all optional: each player knows a different part). */
export interface LiveStats {
  playerName: string;
  /** The video as it is being shown, in pixels. */
  shownWidth?: number | null;
  shownHeight?: number | null;
  /** Frames per second measured over the last second. */
  fps?: number | null;
  /** The bitrate of the HLS level being played, bits per second. */
  levelBps?: number | null;
  throughputBps?: number | null;
  /** The browser's own estimate, used when nothing is downloaded in pieces we can see (direct play). */
  estimateBps?: number | null;
  bufferAhead: number;
  droppedFrames?: number | null;
  totalFrames?: number | null;
  stalls: number;
  stalledMs: number;
  lastError?: string | null;
  appVersion?: string;
  screen?: string;
}

/** 2 -> stereo, 6 -> 5.1, 8 -> 7.1. */
export function channelText(n: number): string {
  if (n === 1) return 'mono';
  if (n === 2) return 'stereo';
  if (n >= 3) return `${n - 1}.1`;
  return `${n} ch`;
}

function trackText(t: PlayTrack | undefined): string {
  if (!t) return '–';
  const parts = [fmtCodec(t.codec), t.language ? t.language.toUpperCase() : ''].filter(Boolean);
  return parts.join(' · ') || '–';
}

/** The first characters of the session id: enough to quote in a report, not enough to use. */
export function shortSession(id: string): string {
  return id.replace(/[^a-zA-Z0-9]/g, '').slice(0, 8);
}

/** The panel's lines. Nothing here is a web address, a token or a host name. */
export function buildSections(s: PlaySession, audioIdx: number | null, subIdx: number | null, live: LiveStats): StatSection[] {
  const audio = s.tracks.filter((t) => t.type === 'audio');
  const a = audio.find((t) => t.index === audioIdx) ?? audio.find((t) => t.default) ?? audio[0];
  const sub = subIdx !== null ? s.subtitles?.find((t) => t.index === subIdx) ?? s.tracks.find((t) => t.index === subIdx) : undefined;
  const res = s.video ? [fmtResolution(s.video.width, s.video.height), s.video.width && s.video.height ? `${s.video.width}×${s.video.height}` : ''].filter(Boolean).join(' ') : '';
  const file = (s.versions ?? []).find((v) => v.fileId === s.fileId);
  const what: StatRow[] = [
    ['Title', s.title ? ('code' in s.title ? `${s.title.showTitle} ${s.title.code}` : s.title.title) : '–'],
    ['Container', s.container === 'other' ? '–' : s.container.toUpperCase()],
    ['Video', s.video ? `${fmtCodec(s.video.codec)}${res ? ` · ${res}` : ''}` : '–'],
    ['Source bitrate', s.video?.bitrateKbps ? fmtBitrate(s.video.bitrateKbps) : '–'],
    ['Audio', trackText(a)],
    ['Subtitles', sub ? `${'codec' in sub && sub.codec ? fmtCodec(sub.codec) : 'On'}${sub.language ? ` · ${sub.language.toUpperCase()}` : ''}` : 'Off'],
  ];
  if (file) {
    what.splice(1, 0, ['Version', file.label]);
    if (file.hdr) what.splice(4, 0, ['HDR', file.hdr.toUpperCase()]);
    if (file.audioChannels) {
      const ai = what.findIndex(([k]) => k === 'Audio');
      what[ai] = ['Audio', `${what[ai][1]} · ${channelText(file.audioChannels)}${file.atmos ? ' · Atmos' : ''}`];
    }
  }
  const how: StatRow[] = [
    ['Mode', modeLabel(s)],
    ...(s.reasons ?? []).map((r, i): StatRow => [i === 0 ? 'Why' : '', r]),
    ['Source', s.sourceLabel],
    ['Session', shortSession(s.id)],
  ];
  const stalled = live.stalls > 0 ? `${live.stalls} (${(live.stalledMs / 1000).toFixed(1)} s)` : '0';
  const going: StatRow[] = [
    ['Network speed', live.throughputBps != null ? fmtRate(live.throughputBps) : live.estimateBps != null ? `${fmtRate(live.estimateBps)} (browser estimate)` : '–'],
    ['Stream needs', fmtRate(live.levelBps ?? (s.video?.bitrateKbps ? s.video.bitrateKbps * 1000 : null))],
    ['Buffer ahead', `${live.bufferAhead.toFixed(1)} s`],
    ['Dropped frames', live.droppedFrames != null ? `${live.droppedFrames}${live.totalFrames ? ` of ${live.totalFrames}` : ''}` : '–'],
    ['Frame rate', live.fps != null && live.fps > 0 ? `${live.fps.toFixed(live.fps % 1 < 0.05 ? 0 : 1)} fps` : '–'],
    ['Stalls', stalled],
    ['Last error', live.lastError || 'None'],
  ];
  const device: StatRow[] = [
    ['App', live.appVersion ? `Web ${live.appVersion}` : 'Web'],
    ['Player', live.playerName],
    ...(live.shownWidth && live.shownHeight ? [['Playing at', `${live.shownWidth}×${live.shownHeight}`] as StatRow] : []),
    ...(live.screen ? [['Screen', live.screen] as StatRow] : []),
  ];
  return [
    { title: 'What is playing', rows: what },
    { title: 'How it is delivered', rows: how },
    { title: 'How it is going', rows: going },
    { title: 'Device', rows: device },
  ];
}

/** The panel as plain text, for the Copy button. */
export function sectionsText(sections: StatSection[]): string {
  return sections.map((s) => [s.title, ...s.rows.map(([k, v]) => (k ? `${k}: ${v}` : `  ${v}`))].join('\n')).join('\n\n');
}
