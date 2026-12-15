import { useCallback, useEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApiError } from '../api/client';
import { createParty, currentParty, forgetParty, leaveParty, partyBeat, partyControl, rememberParty } from '../api/party';
import type { Party } from '../api/party';
import { partyStep } from '../lib/partySync';

const BEAT_MS = 2000;

/**
 * Keeps this player in step with a watch party. Local play, pause and seek (from any control,
 * keyboard or remote) go to the party; what others do arrives with the next beat and is applied
 * to the video. Changes this hook makes itself are not sent back.
 */
export function useWatchParty(titleId: string, video: RefObject<HTMLVideoElement | null>, ready: boolean) {
  const navigate = useNavigate();
  // a Live TV party is the Live TV player's business
  const stored = useRef((() => { const c = currentParty(); return c && !c.live ? c : null; })());
  const [code, setCode] = useState<string | null>(stored.current?.code ?? null);
  const [party, setParty] = useState<Party | null>(null);
  const [ended, setEnded] = useState<string | null>(null);
  const lastVersion = useRef<number | null>(stored.current?.version ?? null);
  const first = useRef(true);
  // The player's own start-up (resume seek, autoplay) isn't the viewer pressing anything: nothing
  // goes to the party until a beat has put this player in step.
  const settled = useRef(false);
  const busy = useRef(0);
  // events this hook caused, so they aren't sent back as if the viewer pressed something
  const quiet = useRef({ play: 0, pause: 0, seeked: 0 });
  const codeRef = useRef(code);
  codeRef.current = code;

  const keep = useCallback((p: Party) => {
    lastVersion.current = p.version;
    rememberParty(p.code, p.titleId, p.version);
    setParty(p);
  }, []);

  const lost = useCallback((e: unknown) => {
    if (e instanceof ApiError && e.status === 404) {
      forgetParty();
      setCode(null);
      setParty(null);
      setEnded('The watch party has ended.');
    }
  }, []);

  const send = useCallback(async (playing: boolean, positionMs: number, moveTo?: string) => {
    const c = codeRef.current;
    if (!c) return;
    busy.current += 1;
    try {
      keep(await partyControl(c, playing, positionMs, moveTo));
    } catch (e) {
      lost(e);
    } finally {
      busy.current -= 1;
    }
  }, [keep, lost]);

  // the viewer's own play / pause / seek
  useEffect(() => {
    const v = video.current;
    if (!v || !code || !ready) return;
    const ms = () => v.currentTime * 1000;
    const on = (kind: 'play' | 'pause' | 'seeked') => () => {
      if (!settled.current) return;
      if (quiet.current[kind] > 0) { quiet.current[kind] -= 1; return; }
      if (kind === 'pause' && v.ended) return;
      void send(kind === 'seeked' ? !v.paused : kind === 'play', ms());
    };
    const handlers = { play: on('play'), pause: on('pause'), seeked: on('seeked') };
    for (const [k, h] of Object.entries(handlers)) v.addEventListener(k, h);
    return () => { for (const [k, h] of Object.entries(handlers)) v.removeEventListener(k, h); };
  }, [video, code, ready, send]);

  // the beat: say where we are, hear where the party is, follow it
  useEffect(() => {
    if (!code || !ready) return;
    let stop = false;
    const tick = async () => {
      const v = video.current;
      if (!v || stop) return;
      const t0 = performance.now();
      let p: Party;
      try {
        p = await partyBeat(code, v.currentTime * 1000, !v.paused && v.readyState < 3);
      } catch (e) {
        lost(e);
        return;
      }
      if (stop || busy.current > 0) return;
      const half = (performance.now() - t0) / 2;
      const before = stored.current?.titleId ?? null;
      const lv = first.current && p.titleId === titleId ? null : lastVersion.current;
      first.current = false;
      const step = partyStep(p, { titleId, positionMs: v.currentTime * 1000, paused: v.paused }, lv, before, half);
      if (step.open) {
        rememberParty(p.code, p.titleId, p.version);
        navigate(`/play/${p.titleId}`, { replace: true });
        return;
      }
      if (step.announce) {
        stored.current = { code: p.code, titleId, version: p.version, live: false };
        await send(!v.paused, v.currentTime * 1000, titleId);
        settled.current = true;
        return;
      }
      if (step.seekMs != null) {
        quiet.current.seeked += 1;
        v.currentTime = step.seekMs / 1000;
      }
      if (step.play === true) {
        quiet.current.play += 1;
        void v.play().catch(() => { quiet.current.play = Math.max(0, quiet.current.play - 1); });
      } else if (step.play === false) {
        quiet.current.pause += 1;
        v.pause();
      }
      stored.current = { code: p.code, titleId: p.titleId, version: p.version, live: false };
      keep(p);
      settled.current = true;
    };
    void tick();
    const id = window.setInterval(() => void tick(), BEAT_MS);
    // a stray quiet count (an event that never came) must not swallow a real press later
    const clear = window.setInterval(() => { quiet.current = { play: 0, pause: 0, seeked: 0 }; }, 8000);
    return () => { stop = true; window.clearInterval(id); window.clearInterval(clear); };
  }, [code, ready, titleId, video, navigate, keep, lost, send]);

  // Leaving the player leaves the party; moving to another episode (or following the party) doesn't.
  useEffect(() => () => {
    window.setTimeout(() => {
      const c = currentParty();
      if (c && !c.live && !window.location.pathname.startsWith('/play/')) {
        forgetParty();
        void leaveParty(c.code).catch(() => undefined);
      }
    }, 1500);
  }, []);

  const start = useCallback(async () => {
    const v = video.current;
    const p = await createParty(titleId, (v?.currentTime ?? 0) * 1000, !!v && !v.paused);
    stored.current = { code: p.code, titleId: p.titleId, version: p.version, live: false };
    lastVersion.current = p.version;
    first.current = false;
    settled.current = true;
    rememberParty(p.code, p.titleId, p.version);
    setEnded(null);
    setParty(p);
    setCode(p.code);
    return p;
  }, [titleId, video]);

  const leave = useCallback(async () => {
    const c = codeRef.current;
    forgetParty();
    setCode(null);
    setParty(null);
    if (c) await leaveParty(c).catch(() => undefined);
  }, []);

  return { party, code, ended, start, leave };
}
