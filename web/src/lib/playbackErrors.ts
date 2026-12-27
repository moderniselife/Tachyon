import { ApiError } from '../api/client';

/** The words for viewers, the same in every app (see "Playback errors" in docs/api.md). */
export const CHANNEL_UNAVAILABLE = "This channel isn't available right now";
export const TITLE_MISSING = "This title isn't in the library any more";
export const STREAM_STOPPED = 'This stream was stopped by the server';
export const SOURCE_SLOW = 'The source is slow, still trying…';
/** A title or channel that hasn't started playing after this long shows SOURCE_SLOW. */
export const SLOW_SOURCE_MS = 10_000;

const DEFAULTS: Record<string, string> = {
  channel_unavailable: CHANNEL_UNAVAILABLE,
  title_missing: TITLE_MISSING,
  stream_stopped: STREAM_STOPPED,
};

/** What to tell the viewer about a failed play or progress request: the server's own words, or the
 *  default for its code when none came, or `fallback`. */
export function playbackErrorText(e: unknown, fallback: string): string {
  if (e instanceof ApiError) {
    const text = e.message.trim();
    const known = DEFAULTS[e.code];
    if (known) return text || known;
    return text || fallback;
  }
  return e instanceof Error && e.message ? e.message : fallback;
}

/** An admin stopped this stream: the server answers 410 `stream_stopped`, with their message. */
export function stoppedMessage(e: unknown): string | null {
  return e instanceof ApiError && e.code === 'stream_stopped' ? playbackErrorText(e, STREAM_STOPPED) : null;
}

/** The same, from a failed hls.js request (its `response.data` is the error body). */
export function stoppedFromResponse(response: { code?: number; data?: unknown } | undefined): string | null {
  if (!response || response.code !== 410) return null;
  const d = response.data;
  try {
    const text = typeof d === 'string' ? d : d && typeof d === 'object' && 'byteLength' in d ? new TextDecoder().decode(d as ArrayBuffer) : '';
    const body = JSON.parse(text) as { error?: { code?: string; message?: string } };
    if (body.error?.code && body.error.code !== 'stream_stopped') return null;
    return body.error?.message?.trim() || STREAM_STOPPED;
  } catch {
    return STREAM_STOPPED;
  }
}

/** Safari plays HLS itself and only says "error". After one, ask the playlist: 410 means an admin stopped the stream. */
export async function probeStopped(url: string): Promise<string | null> {
  try {
    const r = await fetch(url, { cache: 'no-store' });
    if (r.status !== 410) return null;
    return stoppedFromResponse({ code: 410, data: await r.text() });
  } catch {
    return null;
  }
}

/** The server says this playback session no longer exists (410 `session_ended`): it restarted, or
 *  its files are gone. From a failed hls.js request (`response.data` is the error body). */
export function sessionEndedFromResponse(response: { code?: number; data?: unknown } | undefined): boolean {
  if (!response || response.code !== 410) return false;
  const d = response.data;
  try {
    const text = typeof d === 'string' ? d : d && typeof d === 'object' && 'byteLength' in d ? new TextDecoder().decode(d as ArrayBuffer) : '';
    return (JSON.parse(text) as { error?: { code?: string } }).error?.code === 'session_ended';
  } catch {
    return false;
  }
}

/** Safari plays HLS itself and only says "error": ask the playlist whether the session ended. */
export async function probeSessionEnded(url: string): Promise<boolean> {
  try {
    const r = await fetch(url, { cache: 'no-store' });
    return r.status === 410 && sessionEndedFromResponse({ code: 410, data: await r.text() });
  } catch {
    return false;
  }
}
