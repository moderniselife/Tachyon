import { useCallback, useEffect, useState } from 'react';
import { API_BASE, api } from '../api/client';
import { canVote, choiceText, updateLine, type ServerNotice, type UpdateNotice } from './updateVote';

export interface RestartState {
  /** Seconds until the restart that is about to happen, or null. */
  secondsLeft: number | null;
  /** The update vote (or the decided time), when the server has one. */
  update: UpdateNotice | null;
  /** What this account voted for. */
  myVote: string | null;
  vote: (choice: string) => void;
}

/** While something plays: asks the server every 15 s whether it's about to restart for an update
 *  (`/server/notice`), and if so shows how long until it does; and, while an update waits for a
 *  decision, lets the viewer vote on when it goes in. After the restart the player shows "Tachyon
 *  is restarting" and carries on by itself. */
export function useRestartNotice(active: boolean): RestartState {
  const [at, setAt] = useState<number | null>(null);
  const [update, setUpdate] = useState<UpdateNotice | null>(null);
  const [myVote, setMyVote] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    let stop = false;
    const ask = async () => {
      try {
        const r = await fetch(`${API_BASE}/server/notice`, { cache: 'no-store' });
        const v = (await r.json()) as Partial<ServerNotice>;
        if (stop) return;
        setAt(typeof v.restartAt === 'number' ? v.restartAt * 1000 : null);
        let u: UpdateNotice | null = v.update ?? null;
        if (u?.state === 'voting') {
          // signed in: our own vote, and fresh counts
          try {
            const mine = await api.get<{ update: UpdateNotice | null; myVote: string | null }>('/update/poll');
            if (stop) return;
            u = mine.update ?? u;
            setMyVote(mine.myVote);
          } catch {
            // the public notice is enough to show the vote
          }
        }
        setUpdate(u);
      } catch {
        // the server being away is the player's business (it shows "Tachyon is restarting")
      }
    };
    void ask();
    const t = window.setInterval(() => void ask(), 15_000);
    return () => { stop = true; window.clearInterval(t); };
  }, [active]);
  useEffect(() => {
    if (at === null && !update) return;
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [at, update]);
  const vote = useCallback((choice: string) => {
    setMyVote(choice);
    api.post<{ update: UpdateNotice | null; myVote: string | null }>('/update/vote', { choice }).then(
      (r) => { setUpdate(r.update); setMyVote(r.myVote ?? choice); },
      () => { /* closed a moment ago: the next look at the server says so */ },
    );
  }, []);
  return { secondsLeft: at === null || !active ? null : Math.max(0, Math.round((at - now) / 1000)), update: active ? update : null, myVote, vote };
}

export function RestartNotice({ notice }: { notice: RestartState }) {
  const { secondsLeft, update, myVote, vote } = notice;
  const nowSecs = Math.floor(Date.now() / 1000);
  if (secondsLeft !== null) {
    return (
      <div className="pl-restart-notice" role="status" aria-live="polite">
        {secondsLeft > 0
          ? `Tachyon restarts for an update in ${secondsLeft} s. You'll carry on right where you are.`
          : "Tachyon is restarting for an update. You'll carry on right where you are."}
      </div>
    );
  }
  if (!update) return null;
  if (!canVote(update, nowSecs)) {
    return (
      <div className="pl-restart-notice" role="status" aria-live="polite">
        {updateLine(update, nowSecs)}
      </div>
    );
  }
  return (
    <div className="pl-restart-notice pl-update-vote" role="group" aria-label="Server update">
      <p>{updateLine(update, nowSecs)}</p>
      {update.summary.length > 0 && <p className="pl-update-changes">{update.summary.slice(0, 2).join(' · ')}</p>}
      <div className="pl-update-choices">
        {update.choices.map((c) => (
          <button key={c.id} type="button" className={`btn focusable${myVote === c.id ? ' btn-primary' : ''}`} aria-pressed={myVote === c.id} onClick={() => vote(c.id)}>
            {choiceText(c)}
            {c.votes > 0 && <span className="pl-update-count"> · {c.votes}</span>}
          </button>
        ))}
      </div>
    </div>
  );
}
