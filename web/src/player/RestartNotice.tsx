import { useEffect, useState } from 'react';
import { API_BASE } from '../api/client';

/** While something plays: asks the server every 15 s whether it's about to restart for an update
 *  (`/server/notice`), and if so shows how long until it does. After that the player shows
 *  "Tachyon is restarting" and carries on by itself. */
export function useRestartNotice(active: boolean): number | null {
  const [at, setAt] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    let stop = false;
    const ask = async () => {
      try {
        const r = await fetch(`${API_BASE}/server/notice`, { cache: 'no-store' });
        const v = (await r.json()) as { restartAt?: number | null };
        if (!stop) setAt(typeof v.restartAt === 'number' ? v.restartAt * 1000 : null);
      } catch {
        // the server being away is the player's business (it shows "Tachyon is restarting")
      }
    };
    void ask();
    const t = window.setInterval(() => void ask(), 15_000);
    return () => { stop = true; window.clearInterval(t); };
  }, [active]);
  useEffect(() => {
    if (at === null) return;
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [at]);
  if (at === null || !active) return null;
  return Math.max(0, Math.round((at - now) / 1000));
}

export function RestartNotice({ secondsLeft }: { secondsLeft: number | null }) {
  if (secondsLeft === null) return null;
  return (
    <div className="pl-restart-notice" role="status" aria-live="polite">
      {secondsLeft > 0
        ? `Tachyon restarts for an update in ${secondsLeft} s. You'll carry on right where you are.`
        : "Tachyon is restarting for an update. You'll carry on right where you are."}
    </div>
  );
}
