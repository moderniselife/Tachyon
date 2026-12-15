import { useCallback, useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApiError } from '../api/client';
import { createLiveParty, currentParty, forgetParty, leaveParty, partyBeat, partyChannel, rememberParty } from '../api/party';
import type { Party } from '../api/party';

const BEAT_MS = 3000;

/**
 * Watch together on Live TV: everyone in the party watches the same channel. A beat every few
 * seconds keeps this viewer in it; when someone changes channel the party's version goes up and
 * everyone else's player follows to that channel. Changing channel here moves the party.
 */
export function useLiveParty(channelId: string) {
  const navigate = useNavigate();
  const stored = useRef((() => { const c = currentParty(); return c && c.live ? c : null; })());
  const [code, setCode] = useState<string | null>(stored.current?.code ?? null);
  const [party, setParty] = useState<Party | null>(null);
  const [ended, setEnded] = useState<string | null>(null);
  const lastVersion = useRef<number | null>(stored.current?.version ?? null);
  const here = useRef(channelId);
  // a channel change this hook made (following the party), so it isn't sent back
  const following = useRef<string | null>(null);

  const keep = useCallback((p: Party) => {
    lastVersion.current = p.version;
    rememberParty(p.code, '', p.version, true);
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

  // this viewer changed channel: move the party (unless it was the party moving us)
  useEffect(() => {
    here.current = channelId;
    if (following.current === channelId) { following.current = null; return; }
    const c = code;
    if (!c || !party || party.channelId === channelId) return;
    void partyChannel(c, channelId).then(keep, lost);
  }, [channelId]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!code) return;
    let stop = false;
    const tick = async () => {
      let p: Party;
      try {
        p = await partyBeat(code, 0, false);
      } catch (e) {
        lost(e);
        return;
      }
      if (stop) return;
      if (p.kind !== 'live') { // a film party: the film player's
        setCode(null);
        return;
      }
      const moved = !!p.channelId && p.channelId !== here.current;
      if (moved && (lastVersion.current === null || p.version > lastVersion.current)) {
        keep(p);
        following.current = p.channelId!;
        navigate(`/live/${p.channelId}`, { replace: true });
        return;
      }
      if (!moved || p.version >= (lastVersion.current ?? 0)) keep(p);
    };
    void tick();
    const id = window.setInterval(() => void tick(), BEAT_MS);
    return () => { stop = true; window.clearInterval(id); };
  }, [code, navigate, keep, lost]);

  // leaving Live TV leaves the party; changing channel (or following it) doesn't
  useEffect(() => () => {
    window.setTimeout(() => {
      const c = currentParty();
      if (c && c.live && !window.location.pathname.startsWith('/live/')) {
        forgetParty();
        void leaveParty(c.code).catch(() => undefined);
      }
    }, 1500);
  }, []);

  const start = useCallback(async () => {
    const p = await createLiveParty(here.current);
    keep(p);
    setEnded(null);
    setCode(p.code);
    return p;
  }, [keep]);

  const leave = useCallback(async () => {
    const c = code;
    forgetParty();
    setCode(null);
    setParty(null);
    if (c) await leaveParty(c).catch(() => undefined);
  }, [code]);

  return { party, code, ended, start, leave };
}
