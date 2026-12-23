import type { ClientProfile } from '../api/types';

/**
 * The bridge to a native host that embeds this web UI (the Xbox app: WebView2 in a UWP shell).
 * The host injects `window.__tachyonHost = { platform, version }` before the page loads and
 * listens to `window.chrome.webview.postMessage`. Every message, both ways, is an envelope
 * `{ tachyon: 'v1', type, ... }`. Without a host none of this exists and the browser path runs.
 */
export const BRIDGE_VERSION = 'v1';

export interface HostInfo {
  platform: string;
  version?: string;
}

export interface HostPlayRequest {
  /** Absolute URL of the stream (the access token is on its query). */
  url: string;
  /** True for an HLS playlist, false for a file played directly. */
  hls: boolean;
  startMs: number;
  durationMs?: number;
  live?: boolean;
  title?: string;
  subtitle?: string;
  subtitles?: { url: string; language?: string; label?: string; default?: boolean }[];
}

/** Web to host. */
export type HostCommand =
  | ({ type: 'play' } & HostPlayRequest)
  | { type: 'stop' }
  | { type: 'pause' }
  | { type: 'resume' }
  | { type: 'seek'; positionMs: number }
  /** "Switch server": the host opens its own list of servers. */
  | { type: 'servers' };

/** Host to web. */
export type HostEvent =
  | { type: 'progress'; positionMs: number; durationMs: number; paused: boolean }
  | { type: 'state'; state: 'playing' | 'paused' | 'buffering' }
  | { type: 'ended' }
  | { type: 'closed'; positionMs: number }
  | { type: 'error'; message: string }
  /** The last run of the app ended without warning while playing (the host's note of what it was playing). */
  | { type: 'previousRun'; text: string };

interface WebViewHost {
  postMessage(message: unknown): void;
  addEventListener(type: 'message', listener: (e: { data: unknown }) => void): void;
  removeEventListener(type: 'message', listener: (e: { data: unknown }) => void): void;
}

function webview(): WebViewHost | null {
  if (typeof window === 'undefined') return null;
  const w = (window as unknown as { chrome?: { webview?: WebViewHost } }).chrome?.webview;
  return w && typeof w.postMessage === 'function' ? w : null;
}

/** The native host, or null in a plain browser. */
export function hostInfo(): HostInfo | null {
  if (typeof window === 'undefined' || !webview()) return null;
  const h = (window as unknown as { __tachyonHost?: HostInfo }).__tachyonHost;
  return h && typeof h.platform === 'string' ? h : null;
}

export function hasHostPlayer(): boolean {
  return hostInfo() !== null;
}

export function envelope(cmd: HostCommand): { tachyon: typeof BRIDGE_VERSION } & HostCommand {
  return { tachyon: BRIDGE_VERSION, ...cmd };
}

/** Parse a message from the host; null when it isn't one of ours. Accepts objects or JSON text. */
export function parseHostEvent(data: unknown): HostEvent | null {
  let m = data;
  if (typeof m === 'string') {
    try {
      m = JSON.parse(m);
    } catch {
      return null;
    }
  }
  if (!m || typeof m !== 'object') return null;
  const o = m as Record<string, unknown>;
  if (o.tachyon !== BRIDGE_VERSION) return null;
  const num = (v: unknown) => (typeof v === 'number' && isFinite(v) ? v : 0);
  switch (o.type) {
    case 'progress':
      return { type: 'progress', positionMs: num(o.positionMs), durationMs: num(o.durationMs), paused: o.paused === true };
    case 'state':
      return o.state === 'playing' || o.state === 'paused' || o.state === 'buffering' ? { type: 'state', state: o.state } : null;
    case 'ended':
      return { type: 'ended' };
    case 'closed':
      return { type: 'closed', positionMs: num(o.positionMs) };
    case 'error':
      return { type: 'error', message: typeof o.message === 'string' ? o.message : 'Playback failed' };
    case 'previousRun':
      return typeof o.text === 'string' && o.text ? { type: 'previousRun', text: o.text.slice(0, 2000) } : null;
    default:
      return null;
  }
}

export function sendToHost(cmd: HostCommand): boolean {
  const w = webview();
  if (!w) return false;
  w.postMessage(envelope(cmd));
  return true;
}

/** Listen to host events. Returns the unsubscribe function (a no-op without a host). */
export function onHostEvent(fn: (e: HostEvent) => void): () => void {
  const w = webview();
  if (!w) return () => undefined;
  const listener = (e: { data: unknown }) => {
    const ev = parseHostEvent(e.data);
    if (ev) fn(ev);
  };
  w.addEventListener('message', listener);
  return () => w.removeEventListener('message', listener);
}

/** What the Xbox can play natively (Media Foundation hardware decode). */
export const XBOX_PROFILE: ClientProfile = {
  containers: ['mp4', 'mkv'],
  videoCodecs: ['h264', 'hevc', 'vp9', 'av1'],
  // no FLAC: a film with it froze the picture on a console when sent as it is; the server converts the sound only
  audioCodecs: ['aac', 'ac3', 'eac3', 'mp3', 'opus'],
  maxHeight: 2160,
  hdr: true,
  subtitles: ['vtt'],
  hls: true,
  hardwareH264Only: true,
};

/** The same app on a Windows PC: HEVC and AV1 there need Store extensions a PC may not have. */
export const WINDOWS_PROFILE: ClientProfile = {
  ...XBOX_PROFILE,
  videoCodecs: ['h264', 'vp9'],
  audioCodecs: [...XBOX_PROFILE.audioCodecs, 'flac'],
  maxHeight: 2160,
  hdr: false,
};

/** The capability profile of the host, when it has a native player. */
export function hostProfile(): ClientProfile | null {
  const h = hostInfo();
  if (!h) return null;
  if (h.platform === 'xbox') return XBOX_PROFILE;
  if (h.platform === 'windows') return WINDOWS_PROFILE;
  return null;
}
