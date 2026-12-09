import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { api, getToken, mediaUrl } from '../api/client';
import type { MusicQueue, QueueItem, QueueRequest } from '../api/types';
import { absoluteUrl, castLoad, castPlayPause, castSeek, castSource, castStopMedia, endCastSession, getCastState, isLocalOrigin, requestCastSession } from './cast';
import { useCast } from './useCast';
import {
  audioCodecsFor, cycleRepeat, emptyQueue, enqueueLast, enqueueNext, moveItem, nextIndex, preloadIndex, prevAction, removeAt, replayGainVolume, shouldSwitch,
  shuffleUpcoming, gaplessStartSec, type QueueState, type Repeat,
} from './audioQueue';

type Q = QueueState<QueueItem>;

export interface MusicPlayer {
  queue: Q;
  current: QueueItem | null;
  playing: boolean;
  loading: boolean;
  /** Seconds into the current track. */
  position: number;
  /** Seconds; from the tags when the element doesn't know yet. */
  duration: number;
  error: string | null;
  panelOpen: boolean;
  setPanelOpen: (open: boolean) => void;
  /** Replace the queue (album, artist, tracks, library shuffle) and start playing. */
  play: (req: QueueRequest) => Promise<void>;
  addToQueue: (req: QueueRequest, where: 'next' | 'last') => Promise<void>;
  toggle: () => void;
  pause: () => void;
  next: () => void;
  prev: () => void;
  seek: (sec: number) => void;
  jump: (index: number) => void;
  remove: (index: number) => void;
  move: (from: number, to: number) => void;
  clear: () => void;
  cycleRepeat: () => void;
  shuffle: () => void;
  /** Casting is available (a device is around, or we are connected). */
  castAvailable: boolean;
  /** The queue is playing on a Cast device. */
  casting: boolean;
  castDevice: string | null;
  /** Start casting the queue (opens the device picker), or stop. */
  toggleCast: () => void;
}

const Ctx = createContext<MusicPlayer | null>(null);

export function useMusicPlayer(): MusicPlayer {
  const v = useContext(Ctx);
  if (!v) throw new Error('useMusicPlayer outside MusicPlayerProvider');
  return v;
}

/** The profile sent with queue requests: which codecs this browser plays directly. */
function profile() {
  const probe = document.createElement('audio');
  return { audioCodecs: audioCodecsFor((t) => probe.canPlayType(t)) };
}

interface Slot {
  /** The queue item loaded into this element. */
  id: string | null;
  /** Transcoded streams can't be range-seeked; seeking reloads with ?start=, and this is that offset. */
  offset: number;
}

const sec = (ms: number | null | undefined) => (ms ? ms / 1000 : 0);
/** Start loading the next track this long before the current one ends. */
const PRELOAD_LEAD_SEC = 30;
/** Let go of a paused track's stream after this long. */
const RELEASE_AFTER_MS = 45_000;

/**
 * Two <audio> elements: one plays while the other preloads the next track. When a track flows into
 * the next (same album, consecutive) the switch happens just before the end, trimming the encoder
 * padding and delay, so there is no audible gap. Everything else switches on `ended`.
 */
export function MusicPlayerProvider({ children }: { children: ReactNode }) {
  const els = [useRef<HTMLAudioElement>(null), useRef<HTMLAudioElement>(null)];
  const slots = useRef<Slot[]>([{ id: null, offset: 0 }, { id: null, offset: 0 }]);
  const active = useRef(0);
  const queueRef = useRef<Q>(emptyQueue());
  const [queue, setQueueState] = useState<Q>(emptyQueue());
  const [playing, setPlaying] = useState(false);
  const [loading, setLoading] = useState(false);
  const [position, setPosition] = useState(0);
  const [elDuration, setElDuration] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const cast = useCast();
  const [castOn, setCastOn] = useState(false);
  const castActive = castOn && cast.connected;
  const castingRef = useRef(false);
  castingRef.current = castActive;
  const castOffset = useRef(0);
  const wasCasting = useRef(false);

  const setQueue = useCallback((q: Q) => {
    queueRef.current = q;
    setQueueState(q);
  }, []);

  const el = (slot: number) => els[slot].current!;
  const cur = () => el(active.current);

  const srcFor = (item: QueueItem, startSec = 0): string => {
    let url = item.url;
    if (item.method === 'transcode' && startSec > 0) url += `${url.includes('?') ? '&' : '?'}start=${startSec.toFixed(2)}`;
    return mediaUrl(url) ?? url;
  };

  /** Send a track to the Cast device. Transcoded streams can't be range-seeked, so a seek reloads with ?start=. */
  const castTrack = async (item: QueueItem, startSec = 0) => {
    if (isLocalOrigin(window.location.origin)) {
      setError('Open Tachyon at its network address (not localhost) so the Cast device can reach the server.');
      setCastOn(false);
      endCastSession();
      return;
    }
    castOffset.current = item.method === 'transcode' ? startSec : 0;
    const url = srcFor(item, startSec);
    const art = item.art ? mediaUrl(item.art, 600) : null;
    try {
      await castLoad({
        source: castSource({ url, hlsUrl: null, method: 'direct', mime: item.mime }, window.location.origin, getToken()),
        startSec: item.method === 'transcode' ? 0 : startSec,
        title: item.title,
        music: { artist: item.artist, album: item.album },
        image: art ? absoluteUrl(art, window.location.origin) : null,
      });
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not cast this track.');
    }
  };

  /** Where a long-paused track was let go (see RELEASE_AFTER_MS), or null while it holds its stream. */
  const released = useRef<number | null>(null);

  const load = (slot: number, item: QueueItem, startSec = 0) => {
    const e = el(slot);
    slots.current[slot] = { id: item.id, offset: item.method === 'transcode' ? startSec : 0 };
    e.preload = 'auto';
    e.src = srcFor(item, startSec);
    e.volume = replayGainVolume(item.replayGain?.trackGain, item.replayGain?.albumGain);
    e.load();
  };

  /**
   * Make sure the idle element holds the track that follows `index`, once the playing track is
   * within PRELOAD_LEAD_SEC of its end. Loading it any earlier would hold a second connection open
   * for the whole track, and the browser only allows six per server: with a video or another tab
   * open, the rest of the app waits behind them.
   */
  const preload = useCallback((q: Q) => {
    const playingItem = q.items[q.index];
    const e = el(active.current);
    const dur = Number.isFinite(e.duration) && e.duration > 0 ? e.duration : sec(playingItem?.durationMs);
    const early = !!playingItem && dur > 0 && dur - (e.currentTime + slots.current[active.current].offset) > PRELOAD_LEAD_SEC;
    const n = early ? null : preloadIndex(q.items.length, q.index, q.repeat);
    const idle = 1 - active.current;
    if (n === null) {
      if (slots.current[idle].id !== null) {
        el(idle).removeAttribute('src');
        el(idle).load();
        slots.current[idle] = { id: null, offset: 0 };
      }
      return;
    }
    const item = q.items[n];
    if (slots.current[idle].id !== item.id) load(idle, item);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const start = useCallback((q: Q, index: number) => {
    const next = { ...q, index };
    released.current = null;
    setQueue(next);
    const item = next.items[index];
    if (!item) return;
    const a = active.current;
    el(1 - a).pause();
    el(a).pause();
    setError(null);
    setPosition(0);
    setElDuration(sec(item.durationMs));
    if (castingRef.current) {
      void castTrack(item, 0);
      return;
    }
    if (slots.current[a].id !== item.id || el(a).ended) load(a, item);
    else el(a).currentTime = 0;
    setLoading(true);
    void el(a).play().catch((e: unknown) => {
      if (e instanceof DOMException && e.name === 'AbortError') return;
      setError('Playback was blocked or the file could not be opened.');
      setPlaying(false);
    });
    preload(next);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  /** Hand over to the preloaded element. */
  const swapTo = useCallback((index: number) => {
    const q = queueRef.current;
    const item = q.items[index];
    if (!item) return;
    const idle = 1 - active.current;
    if (castingRef.current || slots.current[idle].id !== item.id) {
      // not preloaded (queue was edited): load and play the slow way
      start(q, index);
      return;
    }
    const from = cur();
    const e = el(idle);
    const skip = item.method === 'direct' ? gaplessStartSec(item) : 0;
    if (skip > 0 && e.currentTime < skip) e.currentTime = skip;
    void e.play().catch(() => setPlaying(false));
    from.pause();
    active.current = idle;
    const nq = { ...q, index };
    setQueue(nq);
    setPosition(skip);
    setElDuration(sec(item.durationMs));
    preload(nq);
  }, [start]); // eslint-disable-line react-hooks/exhaustive-deps

  const advance = useCallback((manual: boolean) => {
    const q = queueRef.current;
    const n = nextIndex(q.items.length, q.index, q.repeat, manual);
    if (n === null) {
      setPlaying(false);
      const e = cur();
      e.pause();
      if (castingRef.current) castStopMedia();
      return;
    }
    if (n === q.index) {
      start(q, n);
      return;
    }
    // A manual skip or a normal end uses the preloaded element when it holds the right track.
    swapTo(n);
  }, [start, swapTo]); // eslint-disable-line react-hooks/exhaustive-deps

  // element events (the same handlers serve both elements; only the active one matters)
  useEffect(() => {
    const handlers: (() => void)[] = [];
    els.forEach((r, slot) => {
      const e = r.current!;
      const isActive = () => active.current === slot && !castingRef.current;
      const on = (name: string, fn: () => void) => {
        e.addEventListener(name, fn);
        handlers.push(() => e.removeEventListener(name, fn));
      };
      on('playing', () => { if (isActive()) { setPlaying(true); setLoading(false); } });
      on('pause', () => { if (isActive() && !e.ended) setPlaying(false); });
      on('waiting', () => { if (isActive()) setLoading(true); });
      on('canplay', () => { if (isActive()) setLoading(false); });
      on('durationchange', () => { if (isActive() && Number.isFinite(e.duration) && e.duration > 0 && slots.current[slot].offset === 0) setElDuration(e.duration); });
      on('ended', () => { if (isActive()) advance(false); });
      on('error', () => { if (isActive() && e.getAttribute('src')) { setError('This track could not be played.'); setLoading(false); setPlaying(false); } });
    });
    return () => handlers.forEach((h) => h());
  }, [advance]); // eslint-disable-line react-hooks/exhaustive-deps

  // ~50 ms clock while playing: position for the UI and the gapless switch point
  useEffect(() => {
    if (!playing) return;
    const t = window.setInterval(() => {
      if (castingRef.current) return;
      const e = cur();
      const q = queueRef.current;
      const item = q.items[q.index];
      if (!item) return;
      const pos = e.currentTime + slots.current[active.current].offset;
      setPosition((p) => (Math.abs(p - pos) >= 0.2 ? pos : p));
      const n = nextIndex(q.items.length, q.index, q.repeat);
      const p = preloadIndex(q.items.length, q.index, q.repeat);
      const dur = Number.isFinite(e.duration) && e.duration > 0 ? e.duration : sec(item.durationMs);
      if (p !== null && dur > 0 && dur - pos <= PRELOAD_LEAD_SEC && slots.current[1 - active.current].id !== q.items[p].id) preload(q);
      if (n !== null && n !== q.index && shouldSwitch(item, q.items[n], e.currentTime, e.duration)) swapTo(n);
    }, 50);
    return () => window.clearInterval(t);
  }, [playing, swapTo, preload]); // eslint-disable-line react-hooks/exhaustive-deps

  const build = useCallback(async (req: QueueRequest): Promise<MusicQueue> => api.post<MusicQueue>('/music/queue', { profile: profile(), ...req }), []);

  const play = useCallback(async (req: QueueRequest) => {
    setError(null);
    const r = await build(req);
    if (r.items.length === 0) return;
    start({ ...queueRef.current, items: r.items, index: r.index }, r.index);
  }, [build, start]);

  const addToQueue = useCallback(async (req: QueueRequest, where: 'next' | 'last') => {
    const r = await build(req);
    const q = queueRef.current;
    const nq = where === 'next' ? enqueueNext(q, r.items) : enqueueLast(q, r.items);
    setQueue(nq);
    if (q.index < 0 && nq.items.length) start(nq, 0);
    else preload(nq);
  }, [build, start, preload, setQueue]);

  // Paused for a while: let go of the stream (a paused <audio> keeps its connection open) and
  // pick it up again from the same spot on play.
  useEffect(() => {
    if (playing || castingRef.current || queueRef.current.index < 0) return;
    const t = window.setTimeout(() => {
      const e = cur();
      if (!e.paused || castingRef.current || released.current !== null || !e.getAttribute('src')) return;
      released.current = e.currentTime + slots.current[active.current].offset;
      for (const s of [0, 1]) {
        el(s).removeAttribute('src');
        el(s).load();
        slots.current[s] = { id: null, offset: 0 };
      }
    }, RELEASE_AFTER_MS);
    return () => window.clearTimeout(t);
  }, [playing]); // eslint-disable-line react-hooks/exhaustive-deps

  const resumeReleased = () => {
    const q = queueRef.current;
    const item = q.items[q.index];
    const pos = released.current ?? 0;
    released.current = null;
    if (!item) return;
    const a = active.current;
    load(a, item, pos);
    if (item.method !== 'transcode') el(a).currentTime = pos;
    setLoading(true);
    void el(a).play().catch(() => setPlaying(false));
  };

  const toggle = useCallback(() => {
    const e = cur();
    if (queueRef.current.index < 0) return;
    if (castingRef.current) {
      castPlayPause();
      return;
    }
    if (released.current !== null) {
      resumeReleased();
      return;
    }
    if (e.paused) void e.play().catch(() => undefined);
    else e.pause();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const prev = useCallback(() => {
    const q = queueRef.current;
    const a = prevAction(castingRef.current ? getCastState().position + castOffset.current : cur().currentTime + slots.current[active.current].offset, q.items.length, q.index, q.repeat);
    if (!a) return;
    if ('restart' in a) start(q, q.index);
    else start(q, a.to);
  }, [start]); // eslint-disable-line react-hooks/exhaustive-deps

  const seek = useCallback((s: number) => {
    const q = queueRef.current;
    const item = q.items[q.index];
    if (!item) return;
    if (castingRef.current) {
      if (item.method === 'transcode') void castTrack(item, s);
      else castSeek(s);
      setPosition(s);
      return;
    }
    if (released.current !== null) {
      released.current = s;
      setPosition(s);
      return;
    }
    const e = cur();
    if (item.method === 'transcode') {
      const was = !e.paused;
      load(active.current, item, s);
      if (was) void e.play().catch(() => undefined);
    } else {
      e.currentTime = s;
    }
    setPosition(s);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const remove = useCallback((i: number) => {
    const q = queueRef.current;
    const wasCurrent = i === q.index;
    const nq = removeAt(q, i);
    setQueue(nq);
    if (nq.items.length === 0) {
      cur().pause();
      cur().removeAttribute('src');
      slots.current[active.current] = { id: null, offset: 0 };
      setPlaying(false);
      return;
    }
    if (wasCurrent) start(nq, nq.index);
    else preload(nq);
  }, [start, preload, setQueue]); // eslint-disable-line react-hooks/exhaustive-deps

  const move = useCallback((from: number, to: number) => {
    const nq = moveItem(queueRef.current, from, to);
    setQueue(nq);
    preload(nq);
  }, [preload, setQueue]);

  const clear = useCallback(() => {
    [0, 1].forEach((s) => {
      el(s).pause();
      el(s).removeAttribute('src');
      slots.current[s] = { id: null, offset: 0 };
    });
    setQueue({ ...emptyQueue(), repeat: queueRef.current.repeat });
    setPlaying(false);
    setPosition(0);
    setPanelOpen(false);
  }, [setQueue]); // eslint-disable-line react-hooks/exhaustive-deps

  const cycle = useCallback(() => {
    const q = { ...queueRef.current, repeat: cycleRepeat(queueRef.current.repeat) as Repeat };
    setQueue(q);
    preload(q);
  }, [preload, setQueue]);

  const shuffle = useCallback(() => {
    const q = shuffleUpcoming(queueRef.current);
    setQueue(q);
    preload(q);
  }, [preload, setQueue]);

  const current = queue.items[queue.index] ?? null;

  // Cast on/off: hand the current track to the device, or take it back at the remote position.
  useEffect(() => {
    if (castActive) {
      const q = queueRef.current;
      const item = q.items[q.index];
      const secs = cur().currentTime + slots.current[active.current].offset;
      els.forEach((r) => r.current?.pause());
      if (item) void castTrack(item, secs);
    } else if (wasCasting.current) {
      setCastOn(false);
      const q = queueRef.current;
      const item = q.items[q.index];
      const secs = getCastState().position + castOffset.current;
      castOffset.current = 0;
      if (item) {
        const e = cur();
        if (item.method === 'transcode') load(active.current, item, secs);
        else e.currentTime = secs;
        void e.play().catch(() => undefined);
      }
    }
    wasCasting.current = castActive;
  }, [castActive]); // eslint-disable-line react-hooks/exhaustive-deps

  // Mirror the remote player.
  useEffect(() => {
    if (!castActive) return;
    setPlaying(!cast.paused && cast.playerState !== 'IDLE');
    setLoading(cast.playerState === 'BUFFERING');
    setPosition(cast.position + castOffset.current);
    if (cast.duration > 0 && castOffset.current === 0) setElDuration(cast.duration);
  }, [castActive, cast.paused, cast.playerState, cast.position, cast.duration]);
  useEffect(() => {
    if (castActive && cast.ended) advance(false);
  }, [castActive, cast.ended]); // eslint-disable-line react-hooks/exhaustive-deps

  const toggleCast = useCallback(() => {
    if (castOn) {
      setCastOn(false);
      endCastSession();
      return;
    }
    setCastOn(true);
    if (!getCastState().connected) void requestCastSession().then(() => { if (!getCastState().connected) setCastOn(false); });
  }, [castOn]);

  // lock-screen / media-key controls
  useEffect(() => {
    if (!('mediaSession' in navigator)) return;
    const ms = navigator.mediaSession;
    if (!current) {
      ms.metadata = null;
      return;
    }
    const art = current.art ? mediaUrl(current.art) : null;
    ms.metadata = new MediaMetadata({ title: current.title, artist: current.artist, album: current.album, artwork: art ? [{ src: art }] : [] });
    ms.setActionHandler('play', toggle);
    ms.setActionHandler('pause', toggle);
    ms.setActionHandler('nexttrack', () => advance(true));
    ms.setActionHandler('previoustrack', prev);
    ms.setActionHandler('seekto', (d) => { if (d.seekTime != null) seek(d.seekTime); });
  }, [current, toggle, advance, prev, seek]);

  const value = useMemo<MusicPlayer>(
    () => ({
      queue, current, playing, loading, position,
      duration: elDuration || sec(current?.durationMs),
      castAvailable: cast.showButton, casting: castActive, castDevice: cast.device, toggleCast,
      error, panelOpen, setPanelOpen, play, addToQueue, toggle, pause: () => { if (castingRef.current) { if (!getCastState().paused) castPlayPause(); } else cur().pause(); }, next: () => advance(true), prev, seek,
      jump: (i: number) => start(queueRef.current, i), remove, move, clear, cycleRepeat: cycle, shuffle,
    }),
    [queue, current, playing, loading, position, elDuration, cast.showButton, castActive, cast.device, toggleCast, error, panelOpen, play, addToQueue, toggle, advance, prev, seek, start, remove, move, clear, cycle, shuffle], // eslint-disable-line react-hooks/exhaustive-deps
  );

  return (
    <Ctx.Provider value={value}>
      {children}
      <audio ref={els[0]} preload="auto" className="sr-only" aria-hidden="true" />
      <audio ref={els[1]} preload="auto" className="sr-only" aria-hidden="true" />
    </Ctx.Provider>
  );
}
