import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { PlaySubtitle } from '../api/types';
import {
  CAST_APP_ID, CAST_SDK_URL, absoluteUrl, activeTrackIds, attachCast, buildLoadRequest, castLoad, castProfile, castSeek, castSource, deviceSupportsUhd, getCastState,
  initialRemote, isCastBrowser, isLocalOrigin, loadCastSdk, remoteReducer, resetCastForTests, shouldLoadCastSdk, subtitlesToCastTracks, type CastFramework, type ChromeCast,
} from './cast';

const CHROME = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36';
const EDGE = `${CHROME} Edg/126.0.0.0`;
const SAFARI = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15';
const FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:127.0) Gecko/20100101 Firefox/127.0';
const IOS_CHROME = 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/126.0.0.0 Mobile/15E148 Safari/604.1';

const sub = (o: Partial<PlaySubtitle> = {}): PlaySubtitle => ({ index: 3, language: 'eng', title: null, codec: 'subrip', url: '/api/v1/subtitles/abc/3.vtt', external: false, forced: false, default: false, ...o });

describe('browser gating', () => {
  it('allows Chrome and Edge only', () => {
    expect(isCastBrowser(CHROME)).toBe(true);
    expect(isCastBrowser(EDGE)).toBe(true);
    for (const ua of [SAFARI, FIREFOX, IOS_CHROME]) expect(isCastBrowser(ua)).toBe(false);
  });
  it('honours the setting and mock mode', () => {
    expect(shouldLoadCastSdk({ ua: CHROME, enabled: true })).toBe(true);
    expect(shouldLoadCastSdk({ ua: CHROME, enabled: false })).toBe(false);
    expect(shouldLoadCastSdk({ ua: CHROME, enabled: true, mock: true })).toBe(false);
    expect(shouldLoadCastSdk({ ua: SAFARI, enabled: true })).toBe(false);
  });
});

describe('castProfile', () => {
  it('is H.264 at 1080p by default', () => {
    const p = castProfile();
    expect(p).toEqual({ containers: ['mp4', 'ts'], videoCodecs: ['h264'], audioCodecs: ['aac', 'ac3', 'eac3', 'mp3'], maxHeight: 1080, hdr: false, subtitles: ['vtt'], hls: true, hardwareH264Only: true });
  });
  it('adds HEVC and 2160p for 4K devices', () => {
    const p = castProfile({ uhd: true });
    expect(p.videoCodecs).toEqual(['h264', 'hevc']);
    expect(p.maxHeight).toBe(2160);
  });
  it('guesses 4K from the model name', () => {
    expect(deviceSupportsUhd('Chromecast Ultra')).toBe(true);
    expect(deviceSupportsUhd('Chromecast')).toBe(false);
    expect(deviceSupportsUhd('Google Home Mini')).toBe(false);
    expect(deviceSupportsUhd(null)).toBe(false);
  });
});

describe('urls', () => {
  it('makes urls absolute and adds a token only when asked and absent', () => {
    expect(absoluteUrl('/api/v1/hls/s1/master.m3u8', 'http://tachyon.lan:8080')).toBe('http://tachyon.lan:8080/api/v1/hls/s1/master.m3u8');
    expect(absoluteUrl('/stream/a/b.mp4', 'http://h', 'tok')).toBe('http://h/stream/a/b.mp4?token=tok');
    expect(absoluteUrl('/stream/a/b.mp4?token=x', 'http://h', 'tok')).toBe('http://h/stream/a/b.mp4?token=x');
  });
  it('detects origins a cast device cannot reach', () => {
    expect(isLocalOrigin('http://localhost:5173')).toBe(true);
    expect(isLocalOrigin('http://127.0.0.1:8080')).toBe(true);
    expect(isLocalOrigin('http://192.168.1.5:8080')).toBe(false);
    expect(isLocalOrigin('https://tv.example.org')).toBe(false);
  });
  it('uses the hls url without a token, direct urls with one', () => {
    const hls = castSource({ url: '/api/v1/hls/s/master.m3u8', hlsUrl: '/api/v1/hls/s/master.m3u8', method: 'remux', mime: 'application/vnd.apple.mpegurl' }, 'http://h', 'tok');
    expect(hls).toEqual({ url: 'http://h/api/v1/hls/s/master.m3u8', contentType: 'application/x-mpegURL', hls: true });
    const direct = castSource({ url: '/stream/s/f.mp4', hlsUrl: null, method: 'direct', mime: 'video/mp4' }, 'http://h', 'tok');
    expect(direct).toEqual({ url: 'http://h/stream/s/f.mp4?token=tok', contentType: 'video/mp4', hls: false });
  });
});

describe('subtitle tracks', () => {
  it('maps subtitles to absolute WebVTT text tracks with unique ids', () => {
    const t = subtitlesToCastTracks([sub(), sub({ index: 0, language: null, title: 'Forced', forced: true, url: '/api/v1/subtitles/abc/0.vtt' })], 'http://h');
    expect(t[0]).toMatchObject({ trackId: 4, type: 'TEXT', subtype: 'SUBTITLES', trackContentId: 'http://h/api/v1/subtitles/abc/3.vtt', trackContentType: 'text/vtt', language: 'eng', name: 'ENG', index: 3 });
    expect(t[1]).toMatchObject({ trackId: 1, subtype: 'CAPTIONS', name: 'Forced' });
    expect(new Set(t.map((x) => x.trackId)).size).toBe(2);
  });
  it('picks the active track ids', () => {
    const t = subtitlesToCastTracks([sub()], 'http://h');
    expect(activeTrackIds(3, t)).toEqual([4]);
    expect(activeTrackIds(null, t)).toEqual([]);
    expect(activeTrackIds(9, t)).toEqual([]);
  });
});

describe('remoteReducer', () => {
  it('follows the cast state', () => {
    let s = remoteReducer(initialRemote, { type: 'cast-state', castState: 'NOT_CONNECTED' });
    expect(s).toMatchObject({ available: true, connected: false });
    s = remoteReducer(s, { type: 'cast-state', castState: 'CONNECTING' });
    expect(s.connecting).toBe(true);
    s = remoteReducer(s, { type: 'cast-state', castState: 'NO_DEVICES_AVAILABLE' });
    expect(s.available).toBe(false);
  });
  it('tracks a session and its player fields', () => {
    let s = remoteReducer(initialRemote, { type: 'session-start', device: 'Living Room', model: 'Chromecast Ultra' });
    expect(s).toMatchObject({ connected: true, device: 'Living Room', model: 'Chromecast Ultra' });
    s = remoteReducer(s, { type: 'media-loading', position: 90 });
    expect(s).toMatchObject({ position: 90, playerState: 'BUFFERING', paused: false });
    for (const [field, value] of [['currentTime', 95.5], ['duration', 3600], ['isPaused', true], ['volumeLevel', 0.4], ['isMuted', true], ['playerState', 'PAUSED']] as const) {
      s = remoteReducer(s, { type: 'field', field, value });
    }
    expect(s).toMatchObject({ position: 95.5, duration: 3600, paused: true, volume: 0.4, muted: true, playerState: 'PAUSED' });
  });
  it('ignores junk values and unknown fields', () => {
    const s = remoteReducer(initialRemote, { type: 'field', field: 'currentTime', value: 'x' });
    expect(s).toBe(initialRemote);
    expect(remoteReducer(initialRemote, { type: 'field', field: 'playerState', value: 'WAT' })).toBe(initialRemote);
    expect(remoteReducer(initialRemote, { type: 'field', field: 'mediaInfo', value: {} })).toBe(initialRemote);
  });
  it('marks the end, and keeps the position after the session ends', () => {
    let s = remoteReducer({ ...initialRemote, connected: true, position: 120 }, { type: 'ended' });
    expect(s).toMatchObject({ ended: true, paused: true });
    s = remoteReducer(s, { type: 'session-end' });
    expect(s).toMatchObject({ connected: false, device: null, position: 120, ended: false });
  });
});

// ---- a fake SDK ----

type Handler = (e: Record<string, unknown>) => void;
function fakeSdk() {
  const ctxHandlers: Record<string, Handler> = {};
  const ctrlHandlers: Record<string, Handler> = {};
  const loaded: unknown[] = [];
  const calls: string[] = [];
  const session = {
    getCastDevice: () => ({ friendlyName: 'Den TV', modelName: 'Chromecast Ultra' }),
    loadMedia: vi.fn((req: unknown) => { loaded.push(req); return Promise.resolve(undefined); }),
    getMediaSession: () => ({ idleReason: 'FINISHED', editTracksInfo: vi.fn() }),
  };
  let current: typeof session | null = null;
  const ctx = {
    setOptions: vi.fn(),
    addEventListener: (t: string, h: Handler) => { ctxHandlers[t] = h; },
    requestSession: vi.fn(() => Promise.resolve()),
    getCurrentSession: () => current,
    endCurrentSession: vi.fn(),
    getCastState: () => 'NOT_CONNECTED',
  };
  const player = { currentTime: 0, volumeLevel: 1, playerState: null as string | null };
  const controller = {
    addEventListener: (t: string, h: Handler) => { ctrlHandlers[t] = h; },
    playOrPause: () => calls.push('playOrPause'),
    seek: () => calls.push(`seek:${player.currentTime}`),
    stop: () => calls.push('stop'),
    setVolumeLevel: () => calls.push('volume'),
    muteOrUnmute: () => calls.push('mute'),
  };
  const fw = {
    CastContext: { getInstance: () => ctx },
    CastContextEventType: { CAST_STATE_CHANGED: 'caststate', SESSION_STATE_CHANGED: 'sessionstate' },
    RemotePlayer: function () { return player; },
    RemotePlayerController: function () { return controller; },
    RemotePlayerEventType: { ANY_CHANGED: 'any' },
  } as unknown as CastFramework;
  class Plain { [k: string]: unknown; constructor(...a: unknown[]) { this.args = a; } }
  const ch = {
    cast: {
      AutoJoinPolicy: { ORIGIN_SCOPED: 'origin_scoped' },
      Image: Plain,
      media: {
        MediaInfo: class extends Plain { constructor(public url: string, public contentType: string) { super(url, contentType); } },
        GenericMediaMetadata: Plain, MusicTrackMediaMetadata: Plain,
        StreamType: { BUFFERED: 'BUFFERED', LIVE: 'LIVE' },
        Track: class extends Plain { constructor(public trackId: number, public type: string) { super(trackId, type); } },
        TrackType: { TEXT: 'TEXT' }, TextTrackType: { SUBTITLES: 'SUBTITLES', CAPTIONS: 'CAPTIONS' },
        LoadRequest: class extends Plain { constructor(public media: unknown) { super(media); } },
        EditTracksInfoRequest: Plain,
      },
    },
  } as unknown as ChromeCast;
  return { fw, ch, ctx, ctxHandlers, ctrlHandlers, session, setSession: () => { current = session; }, loaded, calls, player };
}

describe('attachCast with a mocked SDK', () => {
  beforeEach(() => resetCastForTests());

  it('uses the Default Media Receiver and follows events into the store', () => {
    const k = fakeSdk();
    attachCast(k.fw, k.ch);
    expect(k.ctx.setOptions).toHaveBeenCalledWith(expect.objectContaining({ receiverApplicationId: CAST_APP_ID, autoJoinPolicy: 'origin_scoped' }));
    expect(getCastState().available).toBe(true);
    k.setSession();
    k.ctxHandlers.sessionstate({ sessionState: 'SESSION_STARTED' });
    expect(getCastState()).toMatchObject({ connected: true, device: 'Den TV', model: 'Chromecast Ultra' });
    k.ctrlHandlers.any({ field: 'currentTime', value: 42 });
    k.ctrlHandlers.any({ field: 'playerState', value: 'IDLE' });
    expect(getCastState()).toMatchObject({ position: 42, ended: true });
    k.ctxHandlers.sessionstate({ sessionState: 'SESSION_ENDED' });
    expect(getCastState().connected).toBe(false);
  });

  it('loads media and seeks the remote player', async () => {
    const k = fakeSdk();
    attachCast(k.fw, k.ch);
    k.setSession();
    await castLoad({
      source: { url: 'http://h/api/v1/hls/s/master.m3u8', contentType: 'application/x-mpegURL', hls: true },
      startSec: 61, title: 'Film', subtitle: '2024', image: 'http://h/art.jpg',
      tracks: subtitlesToCastTracks([sub()], 'http://h'), activeTrackIds: [4],
    });
    const req = k.loaded[0] as { media: Record<string, unknown>; currentTime: number; autoplay: boolean; activeTrackIds: number[] };
    expect(req).toMatchObject({ currentTime: 61, autoplay: true, activeTrackIds: [4] });
    expect(req.media).toMatchObject({ url: 'http://h/api/v1/hls/s/master.m3u8', contentType: 'application/x-mpegURL', streamType: 'BUFFERED', hlsSegmentFormat: 'fmp4' });
    expect((req.media.tracks as { trackContentId: string }[])[0].trackContentId).toBe('http://h/api/v1/subtitles/abc/3.vtt');
    expect((req.media.metadata as { title: string }).title).toBe('Film');
    castSeek(30);
    expect(k.calls).toContain('seek:30');
    expect(getCastState().position).toBe(30);
  });

  it('builds live and music requests', () => {
    const k = fakeSdk();
    const live = buildLoadRequest(k.ch, { source: { url: 'http://h/l.m3u8', contentType: 'application/x-mpegURL', hls: true }, live: true, startSec: 50, title: '7 Seven' }) as unknown as { media: { streamType: string }; currentTime?: number };
    expect(live.media.streamType).toBe('LIVE');
    expect(live.currentTime).toBeUndefined();
    const music = buildLoadRequest(k.ch, { source: { url: 'http://h/s.flac', contentType: 'audio/flac', hls: false }, title: 'Song', music: { artist: 'A', album: 'B' } }) as unknown as { media: { metadata: { artist: string; albumName: string }; hlsSegmentFormat?: string } };
    expect(music.media.metadata).toMatchObject({ artist: 'A', albumName: 'B' });
    expect(music.media.hlsSegmentFormat).toBeUndefined();
  });

  it('rejects loading with no session', async () => {
    const k = fakeSdk();
    attachCast(k.fw, k.ch);
    await expect(castLoad({ source: { url: 'x', contentType: 'y', hls: false }, title: 't' })).rejects.toThrow(/Not connected/);
  });
});

describe('loadCastSdk', () => {
  beforeEach(() => resetCastForTests());
  it('adds the sender script once and resolves from the SDK callback', async () => {
    const win = {} as Window & { __onGCastApiAvailable?: (ok: boolean) => void };
    const el: { src?: string; async?: boolean; onerror?: () => void } = {};
    const append = vi.fn();
    const doc = { createElement: () => el, head: { appendChild: append } } as unknown as Document;
    const p = loadCastSdk(doc, win);
    expect(loadCastSdk(doc, win)).toBe(p);
    expect(append).toHaveBeenCalledTimes(1);
    expect(el.src).toBe(CAST_SDK_URL);
    win.__onGCastApiAvailable?.(true);
    await expect(p).resolves.toBe(true);
  });
  it('resolves false when the script fails to load', async () => {
    const el: { onerror?: () => void } = {};
    const doc = { createElement: () => el, head: { appendChild: vi.fn() } } as unknown as Document;
    const p = loadCastSdk(doc, {} as Window);
    el.onerror?.();
    await expect(p).resolves.toBe(false);
  });
});

describe('receiver app id', () => {
  it("uses the server's registered receiver, else the Default Media Receiver", async () => {
    const { receiverAppId } = await import('./cast');
    expect(receiverAppId('a1b2c3d4')).toBe('A1B2C3D4');
    expect(receiverAppId(undefined)).toBe(CAST_APP_ID);
    expect(receiverAppId('nope')).toBe(CAST_APP_ID);
    expect(receiverAppId('')).toBe(CAST_APP_ID);
  });
});
