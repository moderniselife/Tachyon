import { useCallback, useEffect, useRef, useState } from 'react';
import { API_BASE } from '../api/client';

/** What a quick look at the server found. `down`: the connection was refused or a proxy in front
 *  answered 502/503/504, which is what a restart looks like. `slow`: nothing came back in time,
 *  which is a busy server (a slow source, many streams starting), not a restart. */
export type ServerState = 'up' | 'slow' | 'down';

/** One look at /health. Any answer other than 502/503/504 means Tachyon itself is there. */
export async function probeServer(timeoutMs = 10_000): Promise<ServerState> {
  const ctl = new AbortController();
  let timedOut = false;
  const t = window.setTimeout(() => {
    timedOut = true;
    ctl.abort();
  }, timeoutMs);
  try {
    const r = await fetch(`${API_BASE}/health`, { cache: 'no-store', signal: ctl.signal });
    return r.status === 502 || r.status === 503 || r.status === 504 ? 'down' : 'up';
  } catch {
    return timedOut ? 'slow' : 'down';
  } finally {
    window.clearTimeout(t);
  }
}

/** Whether the server answers right now. A single refusal isn't taken as a restart: `down` needs
 *  two looks in a row (`gapMs` apart) to agree. A timeout is `slow`, never `down`. */
export async function serverState(timeoutMs = 10_000, gapMs = 1500): Promise<ServerState> {
  const first = await probeServer(timeoutMs);
  if (first !== 'down') return first;
  await new Promise((r) => window.setTimeout(r, gapMs));
  return probeServer(timeoutMs);
}

/** Polls until the server answers, then calls `onBack` once. `onState` hears each result that
 *  isn't "up" (so the screen can say "restarting" or "slow to answer"). Returns a stop function. */
export function waitForServer(onBack: () => void, everyMs = 3000, onState?: (s: ServerState) => void): () => void {
  let stopped = false;
  let timer = 0;
  const tick = async () => {
    if (stopped) return;
    const s = await serverState();
    if (stopped) return;
    if (s === 'up') {
      onBack();
      return;
    }
    onState?.(s);
    timer = window.setTimeout(() => void tick(), everyMs);
  };
  timer = window.setTimeout(() => void tick(), everyMs);
  return () => { stopped = true; window.clearTimeout(timer); };
}

/** For a player: `check(orElse)` after something failed asks whether the server is there. If it
 *  answers, `orElse` runs (the failure is real: show it). If not, `restarting` turns true until it
 *  answers again and `slow` says which it is: false = "Tachyon is restarting", true = "slow to
 *  answer, still trying". Then `onBack` runs once (start the stream again). */
export function useServerRestart(onBack: () => void): { restarting: boolean; slow: boolean; check: (orElse: () => void) => void } {
  const [state, setState] = useState<ServerState>('up');
  const back = useRef(onBack);
  back.current = onBack;
  const check = useCallback((orElse: () => void) => {
    void serverState().then((s) => (s === 'up' ? orElse() : setState(s)));
  }, []);
  const away = state !== 'up';
  useEffect(() => {
    if (!away) return;
    return waitForServer(
      () => {
        setState('up');
        back.current();
      },
      3000,
      setState,
    );
  }, [away]);
  return { restarting: away, slow: state === 'slow', check };
}
