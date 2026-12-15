import { useCallback, useEffect, useRef, useState } from 'react';
import { API_BASE } from '../api/client';

/** Whether the Tachyon server answers right now (a few seconds at most). A proxy in front answering
 *  502/503 while Tachyon restarts counts as down. */
export async function serverUp(timeoutMs = 4000): Promise<boolean> {
  const ctl = new AbortController();
  const t = window.setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const r = await fetch(`${API_BASE}/health`, { cache: 'no-store', signal: ctl.signal });
    return r.ok;
  } catch {
    return false;
  } finally {
    window.clearTimeout(t);
  }
}

/** Polls until the server answers, then calls `onBack` once. Returns a stop function. */
export function waitForServer(onBack: () => void, everyMs = 3000): () => void {
  let stopped = false;
  let timer = 0;
  const tick = async () => {
    if (stopped) return;
    if (await serverUp()) {
      if (!stopped) onBack();
      return;
    }
    if (!stopped) timer = window.setTimeout(() => void tick(), everyMs);
  };
  timer = window.setTimeout(() => void tick(), everyMs);
  return () => { stopped = true; window.clearTimeout(timer); };
}

/** For a player: `check(orElse)` after something failed asks whether the server is there; if not,
 *  `restarting` turns true (show "Tachyon is restarting") until it answers again, then `onBack`
 *  runs once (start the stream again) and `restarting` turns false. If it is there, `orElse` runs
 *  (the failure is real: show it). */
export function useServerRestart(onBack: () => void): { restarting: boolean; check: (orElse: () => void) => void } {
  const [restarting, setRestarting] = useState(false);
  const back = useRef(onBack);
  back.current = onBack;
  const check = useCallback((orElse: () => void) => {
    void serverUp().then((up) => (up ? orElse() : setRestarting(true)));
  }, []);
  useEffect(() => {
    if (!restarting) return;
    return waitForServer(() => {
      setRestarting(false);
      back.current();
    });
  }, [restarting]);
  return { restarting, check };
}
