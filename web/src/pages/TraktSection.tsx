import { useEffect, useRef, useState } from 'react';
import { describeSync, useTraktActions, useTraktStatus, type TraktLinkStart } from '../api/trakt';

/** The Trakt part of Settings: link with a code, status, sync, toggles, disconnect. */
export default function TraktSection() {
  const status = useTraktStatus();
  const act = useTraktActions();
  const [code, setCode] = useState<TraktLinkStart | null>(null);
  const [outcome, setOutcome] = useState<string | null>(null);
  const { poll, sync } = act;
  const pollRef = useRef(poll.mutateAsync);
  pollRef.current = poll.mutateAsync;
  const syncRef = useRef(sync.mutate);
  syncRef.current = sync.mutate;

  // While a code is showing, ask the server every `interval` seconds until it's linked or gone.
  useEffect(() => {
    if (!code) return;
    let stop = false;
    let timer: ReturnType<typeof setTimeout>;
    const tick = async () => {
      try {
        const r = await pollRef.current();
        if (stop) return;
        if (r.status === 'linked') {
          setCode(null);
          setOutcome(null);
          syncRef.current();
          return;
        }
        if (r.status === 'expired' || r.status === 'denied') {
          setCode(null);
          setOutcome(r.status === 'denied' ? 'Trakt said no. Try connecting again.' : 'That code expired. Try connecting again.');
          return;
        }
      } catch {
        // keep trying until the code expires
      }
      if (!stop) timer = setTimeout(() => void tick(), r_interval(code) * 1000);
    };
    timer = setTimeout(() => void tick(), r_interval(code) * 1000);
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [code]);

  const d = status.data;
  if (!d) return null;
  if (!d.configured && !d.linked) {
    return (
      <section className="set-section" aria-labelledby="set-trakt">
        <h2 id="set-trakt">Trakt</h2>
        <p className="set-note">Trakt isn’t set up on this server. An admin can add a Trakt API app under Admin, Trakt.</p>
      </section>
    );
  }
  return (
    <section className="set-section" aria-labelledby="set-trakt">
      <h2 id="set-trakt">Trakt</h2>
      {!d.linked && !code && (
        <>
          <p className="set-note">Scrobble what this profile watches to Trakt and keep watched history in step.</p>
          <div className="set-actions">
            <button
              type="button"
              className="btn focusable"
              disabled={act.start.isPending}
              onClick={() => {
                setOutcome(null);
                act.start.mutate(undefined, { onSuccess: setCode, onError: () => setOutcome('Could not reach Trakt.') });
              }}
            >
              Connect Trakt
            </button>
          </div>
        </>
      )}
      {code && (
        <div role="status">
          <p className="set-note">
            Go to <a href={code.verificationUrl} target="_blank" rel="noreferrer" className="focusable">{code.verificationUrl}</a> and enter this code:
          </p>
          <p><strong style={{ fontSize: '1.6rem', letterSpacing: '0.15em' }}>{code.userCode}</strong></p>
          <p className="set-note">Waiting for you to approve it…</p>
          <div className="set-actions">
            <button type="button" className="btn focusable" onClick={() => setCode(null)}>Cancel</button>
          </div>
        </div>
      )}
      {outcome && <p className="set-note" role="alert">{outcome}</p>}
      {d.linked && (
        <>
          <p className="set-note">Linked{d.username ? ` as ${d.username}` : ''}.</p>
          {d.error && <p className="set-note" role="alert">{d.error}</p>}
          <label className="set-field set-check" htmlFor="set-trakt-scrobble">
            <input id="set-trakt-scrobble" type="checkbox" className="focusable" checked={d.scrobble ?? true} onChange={(e) => act.prefs.mutate({ scrobble: e.target.checked })} />
            <span>Scrobble what I watch</span>
          </label>
          <label className="set-field set-check" htmlFor="set-trakt-watchlist">
            <input id="set-trakt-watchlist" type="checkbox" className="focusable" checked={d.syncWatchlist ?? false} onChange={(e) => act.prefs.mutate({ syncWatchlist: e.target.checked })} />
            <span>Add my Trakt watchlist to my Tachyon watchlist</span>
          </label>
          <p className="set-note" aria-live="polite">
            {d.syncing ? 'Syncing…' : `Last sync: ${describeSync(d.lastSync)}${d.lastSyncAt ? ` (${new Date(d.lastSyncAt).toLocaleString()})` : ''}`}
          </p>
          <div className="set-actions">
            <button type="button" className="btn focusable" disabled={d.syncing || act.sync.isPending} onClick={() => act.sync.mutate()}>Sync now</button>
            <button type="button" className="btn focusable" disabled={act.unlink.isPending} onClick={() => act.unlink.mutate()}>Disconnect</button>
          </div>
          <p className="set-note">Syncs also run every 12 hours.</p>
        </>
      )}
    </section>
  );
}

const r_interval = (c: TraktLinkStart) => Math.max(1, c.interval);
