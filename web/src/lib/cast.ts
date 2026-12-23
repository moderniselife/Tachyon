// Chromecast (Google Cast Web Sender) support. The pure helpers at the top are unit-tested; the SDK
// itself is loaded lazily, only in Chrome/Edge and only when casting is not switched off, and is
// reached through the small injectable types below so tests can mock it.
import type { ClientProfile, PlaySession, PlaySubtitle } from '../api/types';

export const CAST_APP_ID = 'CC1AD845'; // the Default Media Receiver

/** The receiver to launch: Tachyon's own when the server has one registered (GET /status
 * `castAppId`), else the Default Media Receiver. */
export function receiverAppId(serverAppId?: string | null): string {
  const id = (serverAppId ?? '').trim().toUpperCase();
  return /^[0-9A-F]{8}$/.test(id) ? id : CAST_APP_ID;
}
export const CAST_SDK_URL = 'https://www.gstatic.com/cv/js/sender/v1/cast_sender.js?loadCastFramework=1';
export const CAST_STORE_KEY = 'tachyon.cast';

// ---------------------------------------------------------------- pure helpers

/** The Cast sender only exists in Chrome and Edge (desktop and Android); not iOS, Firefox or Safari. */
export function isCastBrowser(ua: string): boolean {
  if (/CriOS|EdgiOS|FxiOS|OPR\/|Opera|SamsungBrowser/i.test(ua)) return false;
  return /Chrome\/\d+/.test(ua) || /Edg\/\d+/.test(ua);
}

export function shouldLoadCastSdk(opts: { ua: string; enabled: boolean; mock?: boolean }): boolean {
  return opts.enabled && !opts.mock && isCastBrowser(opts.ua);
}

/** Heuristic: the Cast SDK has no 4K flag, only the model name. */
export function deviceSupportsUhd(modelName: string | null | undefined): boolean {
  return !!modelName && /ultra|4k|google tv|chromecast with|nest hub max|shield|bravia|android tv/i.test(modelName) && !/audio/i.test(modelName);
}

/** What a Chromecast plays; `uhd` adds HEVC and 2160p for devices that report 4K. */
export function castProfile(opts: { uhd?: boolean } = {}): ClientProfile {
  return {
    containers: ['mp4', 'ts'],
    videoCodecs: opts.uhd ? ['h264', 'hevc'] : ['h264'],
    audioCodecs: ['aac', 'ac3', 'eac3', 'mp3'],
    maxHeight: opts.uhd ? 2160 : 1080,
    hdr: false,
    subtitles: ['vtt'],
    hls: true,
    hardwareH264Only: true,
  };
}

/** The cast device is on the LAN and can't reach this browser's localhost. */
export function isLocalOrigin(origin: string): boolean {
  try {
    const h = new URL(origin).hostname;
    return h === 'localhost' || h === '127.0.0.1' || h === '[::1]' || h === '::1' || h.endsWith('.localhost');
  } catch {
    return false;
  }
}

/** `/api/v1/...` -> `https://host/api/v1/...`; with a token, added unless the URL already has one. */
export function absoluteUrl(url: string, origin: string, token?: string | null): string {
  const u = new URL(url, origin);
  if (token && !u.searchParams.has('token')) u.searchParams.set('token', token);
  return u.toString();
}

export interface CastSource {
  url: string;
  contentType: string;
  hls: boolean;
}

/**
 * What to load on the receiver. HLS sessions are credentialed by their session id, so no token;
 * a direct session's `/stream` URL needs the token on the query string (see `stream_auth`).
 */
export function castSource(s: Pick<PlaySession, 'url' | 'hlsUrl' | 'method' | 'mime'>, origin: string, token?: string | null): CastSource {
  if (s.hlsUrl) return { url: absoluteUrl(s.hlsUrl, origin), contentType: 'application/x-mpegURL', hls: true };
  return { url: absoluteUrl(s.url, origin, token), contentType: s.mime || 'video/mp4', hls: false };
}

export interface CastTextTrack {
  trackId: number;
  type: 'TEXT';
  subtype: 'SUBTITLES' | 'CAPTIONS';
  trackContentId: string;
  trackContentType: 'text/vtt';
  language: string | null;
  name: string;
  /** The PlaySubtitle.index this came from. */
  index: number;
}

/** Cast track ids are positive and unique; PlaySubtitle.index is not, so shift it by one. */
export const castTrackId = (subtitleIndex: number): number => subtitleIndex + 1;

export function subtitlesToCastTracks(subs: PlaySubtitle[], origin: string): CastTextTrack[] {
  return subs.map((t) => ({
    trackId: castTrackId(t.index),
    type: 'TEXT',
    subtype: t.forced ? 'CAPTIONS' : 'SUBTITLES',
    trackContentId: absoluteUrl(t.url, origin),
    trackContentType: 'text/vtt',
    language: t.language,
    name: t.title ?? (t.language ? t.language.toUpperCase() : `Subtitle ${t.index}`),
    index: t.index,
  }));
}

export function activeTrackIds(subtitleIndex: number | null, tracks: CastTextTrack[]): number[] {
  const t = subtitleIndex === null ? undefined : tracks.find((x) => x.index === subtitleIndex);
  return t ? [t.trackId] : [];
}

export type PlayerState = 'IDLE' | 'PLAYING' | 'PAUSED' | 'BUFFERING';

export interface RemoteState {
  /** A Cast device is on the network (the button is shown). */
  available: boolean;
  connecting: boolean;
  connected: boolean;
  device: string | null;
  model: string | null;
  playerState: PlayerState;
  paused: boolean;
  /** Seconds. Kept after disconnect so the local player can resume from it. */
  position: number;
  duration: number;
  volume: number;
  muted: boolean;
  /** The receiver finished the media (as opposed to it being stopped). */
  ended: boolean;
}

export const initialRemote: RemoteState = {
  available: false, connecting: false, connected: false, device: null, model: null,
  playerState: 'IDLE', paused: true, position: 0, duration: 0, volume: 1, muted: false, ended: false,
};

export type RemoteAction =
  | { type: 'cast-state'; castState: string }
  | { type: 'session-start'; device: string | null; model: string | null }
  | { type: 'session-end' }
  | { type: 'media-loading'; position: number }
  | { type: 'field'; field: string; value: unknown }
  | { type: 'ended' };

const PLAYER_STATES: readonly string[] = ['IDLE', 'PLAYING', 'PAUSED', 'BUFFERING'];

export function remoteReducer(s: RemoteState, a: RemoteAction): RemoteState {
  switch (a.type) {
    case 'cast-state':
      return {
        ...s,
        available: a.castState !== 'NO_DEVICES_AVAILABLE',
        connecting: a.castState === 'CONNECTING',
        connected: a.castState === 'CONNECTED',
      };
    case 'session-start':
      return { ...s, connected: true, connecting: false, available: true, device: a.device, model: a.model, ended: false };
    case 'session-end':
      return { ...s, connected: false, connecting: false, device: null, model: null, playerState: 'IDLE', paused: true, ended: false };
    case 'media-loading':
      return { ...s, position: a.position, duration: 0, ended: false, playerState: 'BUFFERING', paused: false };
    case 'ended':
      return { ...s, ended: true, paused: true, playerState: 'IDLE' };
    case 'field': {
      const v = a.value;
      switch (a.field) {
        case 'currentTime': return typeof v === 'number' ? { ...s, position: v } : s;
        case 'duration': return typeof v === 'number' ? { ...s, duration: v } : s;
        case 'isPaused': return { ...s, paused: !!v };
        case 'volumeLevel': return typeof v === 'number' ? { ...s, volume: v } : s;
        case 'isMuted': return { ...s, muted: !!v };
        case 'playerState':
          return typeof v === 'string' && PLAYER_STATES.includes(v) ? { ...s, playerState: v as PlayerState, ended: v === 'IDLE' ? s.ended : false } : s;
        default: return s;
      }
    }
  }
}

// ---------------------------------------------------------------- SDK typing (just what we use)

export interface CastDeviceLike { friendlyName: string; modelName?: string | null }
interface MediaSessionLike {
  idleReason?: string | null;
  editTracksInfo(req: unknown, ok: () => void, err: (e: unknown) => void): void;
}
interface CastSessionLike {
  getCastDevice(): CastDeviceLike;
  loadMedia(req: unknown): Promise<unknown>;
  getMediaSession(): MediaSessionLike | null;
}
interface CastContextLike {
  setOptions(o: Record<string, unknown>): void;
  addEventListener(type: string, h: (e: { castState?: string; sessionState?: string }) => void): void;
  requestSession(): Promise<unknown>;
  getCurrentSession(): CastSessionLike | null;
  endCurrentSession(stopCasting: boolean): void;
  getCastState(): string;
}
interface RemotePlayerLike { currentTime: number; volumeLevel: number; playerState: string | null }
interface ControllerLike {
  addEventListener(type: string, h: (e: { field: string; value: unknown }) => void): void;
  playOrPause(): void;
  seek(): void;
  stop(): void;
  setVolumeLevel(): void;
  muteOrUnmute(): void;
}
export interface CastFramework {
  CastContext: { getInstance(): CastContextLike };
  CastContextEventType: { CAST_STATE_CHANGED: string; SESSION_STATE_CHANGED: string };
  RemotePlayer: new () => RemotePlayerLike;
  RemotePlayerController: new (p: RemotePlayerLike) => ControllerLike;
  RemotePlayerEventType: { ANY_CHANGED: string };
}
interface MediaInfoLike {
  streamType?: string;
  metadata?: unknown;
  tracks?: unknown[];
  hlsSegmentFormat?: string;
  hlsVideoSegmentFormat?: string;
  duration?: number | null;
}
interface MetaLike { title?: string; subtitle?: string; artist?: string; albumName?: string; images?: unknown[] }
interface LoadRequestLike { currentTime?: number; autoplay?: boolean; activeTrackIds?: number[] }
export interface ChromeCast {
  cast: {
    AutoJoinPolicy: { ORIGIN_SCOPED: string };
    Image: new (url: string) => unknown;
    media: {
      MediaInfo: new (url: string, type: string) => MediaInfoLike;
      GenericMediaMetadata: new () => MetaLike;
      MusicTrackMediaMetadata: new () => MetaLike;
      StreamType: { BUFFERED: string; LIVE: string };
      Track: new (id: number, type: string) => Record<string, unknown>;
      TrackType: { TEXT: string };
      TextTrackType: { SUBTITLES: string; CAPTIONS: string };
      LoadRequest: new (m: MediaInfoLike) => LoadRequestLike;
      EditTracksInfoRequest: new (ids: number[]) => unknown;
      HlsSegmentFormat?: { FMP4: string };
    };
  };
}

// ---------------------------------------------------------------- SDK loading

type CastWindow = Window & {
  cast?: { framework?: CastFramework };
  chrome?: Partial<ChromeCast>;
  __onGCastApiAvailable?: (available: boolean) => void;
};

let sdkPromise: Promise<boolean> | null = null;

/** Add the sender script once; resolves true when the framework is ready, false when unavailable. */
export function loadCastSdk(doc: Document = document, win: CastWindow = window as CastWindow): Promise<boolean> {
  if (sdkPromise) return sdkPromise;
  sdkPromise = new Promise<boolean>((resolve) => {
    win.__onGCastApiAvailable = (ok) => resolve(!!ok);
    const s = doc.createElement('script');
    s.src = CAST_SDK_URL;
    s.async = true;
    s.onerror = () => resolve(false);
    doc.head.appendChild(s);
  });
  return sdkPromise;
}

/** Test hook. */
export function resetCastForTests(): void {
  sdkPromise = null;
  api = null;
  state = initialRemote;
  listeners.clear();
}

// ---------------------------------------------------------------- store

let state: RemoteState = initialRemote;
const listeners = new Set<() => void>();

function dispatch(a: RemoteAction): void {
  const next = remoteReducer(state, a);
  if (next === state) return;
  state = next;
  listeners.forEach((l) => l());
}

export const subscribeCast = (cb: () => void): (() => void) => {
  listeners.add(cb);
  return () => listeners.delete(cb);
};
export const getCastState = (): RemoteState => state;

interface Api {
  fw: CastFramework;
  ch: ChromeCast;
  ctx: CastContextLike;
  player: RemotePlayerLike;
  controller: ControllerLike;
}
let api: Api | null = null;

/** Wire the framework to the store. Idempotent; the globals are injectable for tests. */
export function attachCast(fw: CastFramework, ch: ChromeCast, appId: string = CAST_APP_ID): void {
  if (api) return;
  const ctx = fw.CastContext.getInstance();
  ctx.setOptions({ receiverApplicationId: appId, autoJoinPolicy: ch.cast.AutoJoinPolicy.ORIGIN_SCOPED, resumeSavedSession: false });
  const player = new fw.RemotePlayer();
  const controller = new fw.RemotePlayerController(player);
  api = { fw, ch, ctx, player, controller };

  const deviceOf = () => ctx.getCurrentSession()?.getCastDevice();
  dispatch({ type: 'cast-state', castState: ctx.getCastState() });
  ctx.addEventListener(fw.CastContextEventType.CAST_STATE_CHANGED, (e) => {
    if (e.castState) dispatch({ type: 'cast-state', castState: e.castState });
  });
  ctx.addEventListener(fw.CastContextEventType.SESSION_STATE_CHANGED, (e) => {
    if (e.sessionState === 'SESSION_STARTED' || e.sessionState === 'SESSION_RESUMED') {
      const d = deviceOf();
      dispatch({ type: 'session-start', device: d?.friendlyName ?? null, model: d?.modelName ?? null });
    } else if (e.sessionState === 'SESSION_ENDED') {
      dispatch({ type: 'session-end' });
    }
  });
  controller.addEventListener(fw.RemotePlayerEventType.ANY_CHANGED, (e) => {
    dispatch({ type: 'field', field: e.field, value: e.value });
    if (e.field === 'playerState' && e.value === 'IDLE' && ctx.getCurrentSession()?.getMediaSession()?.idleReason === 'FINISHED') dispatch({ type: 'ended' });
  });
  const d = deviceOf();
  if (d) dispatch({ type: 'session-start', device: d.friendlyName, model: d.modelName ?? null });
}

/** Load the SDK if allowed and wire it up. Safe to call repeatedly; never throws. */
export async function initCast(opts: { enabled: boolean; mock?: boolean; ua?: string; appId?: () => Promise<string | null | undefined> }): Promise<void> {
  if (api) return;
  if (!shouldLoadCastSdk({ ua: opts.ua ?? navigator.userAgent, enabled: opts.enabled, mock: opts.mock })) return;
  try {
    const [loaded, serverId] = await Promise.all([loadCastSdk(), opts.appId?.().catch(() => null) ?? Promise.resolve(null)]);
    if (!loaded) return;
    const w = window as CastWindow;
    if (w.cast?.framework && w.chrome?.cast) attachCast(w.cast.framework, w.chrome as ChromeCast, receiverAppId(serverId));
  } catch {
    /* casting is optional */
  }
}

// ---------------------------------------------------------------- commands

export interface CastLoad {
  source: CastSource;
  live?: boolean;
  startSec?: number;
  title: string;
  subtitle?: string;
  /** Music: shown as artist / album. */
  music?: { artist: string; album: string };
  image?: string | null;
  tracks?: CastTextTrack[];
  activeTrackIds?: number[];
}

/** Build the receiver's load request (separate from sending it so it can be tested). */
export function buildLoadRequest(ch: ChromeCast, l: CastLoad): LoadRequestLike {
  const m = ch.cast.media;
  const info = new m.MediaInfo(l.source.url, l.source.contentType);
  info.streamType = l.live ? m.StreamType.LIVE : m.StreamType.BUFFERED;
  const meta = l.music ? new m.MusicTrackMediaMetadata() : new m.GenericMediaMetadata();
  meta.title = l.title;
  if (l.music) {
    meta.artist = l.music.artist;
    meta.albumName = l.music.album;
  } else if (l.subtitle) {
    meta.subtitle = l.subtitle;
  }
  if (l.image) meta.images = [new ch.cast.Image(l.image)];
  info.metadata = meta;
  if (l.source.hls) {
    info.hlsSegmentFormat = m.HlsSegmentFormat?.FMP4 ?? 'fmp4';
    info.hlsVideoSegmentFormat = 'fmp4';
  }
  info.tracks = (l.tracks ?? []).map((t) => {
    const tr = new m.Track(t.trackId, m.TrackType.TEXT);
    tr.trackContentId = t.trackContentId;
    tr.trackContentType = t.trackContentType;
    tr.subtype = t.subtype === 'CAPTIONS' ? m.TextTrackType.CAPTIONS : m.TextTrackType.SUBTITLES;
    tr.name = t.name;
    if (t.language) tr.language = t.language;
    return tr;
  });
  const req = new m.LoadRequest(info);
  req.autoplay = true;
  if (!l.live && l.startSec && l.startSec > 0) req.currentTime = l.startSec;
  if (l.activeTrackIds?.length) req.activeTrackIds = l.activeTrackIds;
  return req;
}

/** Open the browser's device picker (or, when connected, nothing). */
export async function requestCastSession(): Promise<void> {
  if (!api) return;
  try {
    await api.ctx.requestSession();
  } catch {
    /* the user closed the picker */
  }
}

export function endCastSession(): void {
  api?.ctx.endCurrentSession(true);
}

export async function castLoad(l: CastLoad): Promise<void> {
  if (!api) throw new Error('Cast is not available');
  const session = api.ctx.getCurrentSession();
  if (!session) throw new Error('Not connected to a Cast device');
  dispatch({ type: 'media-loading', position: l.startSec ?? 0 });
  const err = await session.loadMedia(buildLoadRequest(api.ch, l));
  if (err) throw new Error(`The Cast device could not load this (${String(err)}). It must be able to reach this server and the server must allow cross-origin requests.`);
}

export const castPlayPause = (): void => api?.controller.playOrPause();
export const castStopMedia = (): void => api?.controller.stop();
export function castSeek(sec: number): void {
  if (!api) return;
  api.player.currentTime = Math.max(0, sec);
  api.controller.seek();
  dispatch({ type: 'field', field: 'currentTime', value: Math.max(0, sec) });
}
export function castSetVolume(v: number): void {
  if (!api) return;
  api.player.volumeLevel = Math.min(1, Math.max(0, v));
  api.controller.setVolumeLevel();
}
export const castToggleMute = (): void => api?.controller.muteOrUnmute();
export function castSetSubtitles(ids: number[]): void {
  const ms = api?.ctx.getCurrentSession()?.getMediaSession();
  if (!api || !ms) return;
  ms.editTracksInfo(new api.ch.cast.media.EditTracksInfoRequest(ids), () => undefined, () => undefined);
}
