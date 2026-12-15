import { api } from './client';

/** A watch party: one movie or episode played in step for everyone in it, or (`kind: 'live'`) a
 *  Live TV channel everyone watches together, where changing channel moves everyone. */
export interface Party {
  code: string;
  kind?: 'title' | 'live';
  /** Empty for a Live TV party. */
  titleId: string;
  /** A Live TV party's channel. */
  channelId?: string | null;
  title: string;
  showTitle: string | null;
  playing: boolean;
  positionMs: number;
  /** Where the picture is now, worked out by the server when it answered. */
  positionNowMs: number;
  rate: number;
  /** Goes up each time someone plays, pauses, seeks or moves to another title. */
  version: number;
  changedBy: string | null;
  updatedAt: number;
  serverNow: number;
  /** You started it. */
  host: boolean;
  members: { name: string; host: boolean; you: boolean; positionMs: number | null; buffering: boolean }[];
}

export const createParty = (titleId: string, positionMs: number, playing: boolean) =>
  api.post<Party>('/parties', { titleId, positionMs: Math.round(positionMs), playing });
export const getParty = (code: string) => api.get<Party>(`/parties/${encodeURIComponent(code)}`);
export const partyBeat = (code: string, positionMs: number, buffering: boolean) =>
  api.post<Party>(`/parties/${encodeURIComponent(code)}/beat`, { positionMs: Math.round(positionMs), buffering });
export const partyControl = (code: string, playing: boolean, positionMs: number, titleId?: string) =>
  api.post<Party>(`/parties/${encodeURIComponent(code)}/control`, { playing, positionMs: Math.round(positionMs), titleId });
export const createLiveParty = (channelId: string) => api.post<Party>('/parties', { channelId });
/** A Live TV party: move everyone to `channelId`. */
export const partyChannel = (code: string, channelId: string) =>
  api.post<Party>(`/parties/${encodeURIComponent(code)}/control`, { channelId });
export const leaveParty = (code: string) => api.post<unknown>(`/parties/${encodeURIComponent(code)}/leave`, {});

const KEY = 'tachyon.party';
/** The party this tab is in, and the title the party was on when we last heard (to tell "we moved
 *  on to the next episode" from "the party moved on without us"). */
export function currentParty(): { code: string; titleId: string; version: number | null; live: boolean } | null {
  try {
    const v = JSON.parse(sessionStorage.getItem(KEY) ?? 'null') as { code?: unknown; titleId?: unknown; version?: unknown; live?: unknown } | null;
    return v && typeof v.code === 'string' && typeof v.titleId === 'string'
      ? { code: v.code, titleId: v.titleId, version: typeof v.version === 'number' ? v.version : null, live: v.live === true }
      : null;
  } catch {
    return null;
  }
}
export function rememberParty(code: string, titleId: string, version: number | null, live = false) {
  try { sessionStorage.setItem(KEY, JSON.stringify({ code, titleId, version, live })); } catch { /* private mode */ }
}
export function forgetParty() {
  try { sessionStorage.removeItem(KEY); } catch { /* private mode */ }
}

export const partyLink = (code: string) => `${window.location.origin}/party/${code}`;
