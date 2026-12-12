import { describePlexSync, usePlexWatchActions, usePlexWatchStatus } from '../api/plexWatch';
import { PlexLink } from '../components/PlexLink';

/** The Plex part of Settings: link the account, see what came across, choose what goes back. */
export default function PlexSection() {
  const status = usePlexWatchStatus();
  const act = usePlexWatchActions();
  const d = status.data;
  if (!d) return null;
  const old = d.oldDatabase;
  return (
    <section className="set-section" aria-labelledby="set-plex">
      <h2 id="set-plex">Plex watch history</h2>
      {!d.linked && (
        <>
          <p className="set-note">Bring in what this profile watched on Plex, and keep marking things watched on Plex as you watch here.</p>
          <div className="set-actions"><PlexLink onLinked={() => act.sync.reset()} /></div>
        </>
      )}
      {d.linked && (
        <>
          <p className="set-note">Linked{d.username ? ` as ${d.username}` : ''}.</p>
          {d.error && <p className="set-note" role="alert">{d.error}</p>}
          <label className="set-field set-check" htmlFor="set-plex-send">
            <input id="set-plex-send" type="checkbox" className="focusable" checked={d.sendToPlex ?? true} onChange={(e) => act.prefs.mutate({ sendToPlex: e.target.checked })} />
            <span>Mark what I finish here as watched on Plex</span>
          </label>
          <label className="set-field set-check" htmlFor="set-plex-earlier">
            <input id="set-plex-earlier" type="checkbox" className="focusable" checked={d.sendEarlier ?? false} disabled={!d.sendToPlex} onChange={(e) => act.prefs.mutate({ sendEarlier: e.target.checked })} />
            <span>Also send what I watched here before linking (dated when I watched it)</span>
          </label>
          <p className="set-note" aria-live="polite">
            {d.syncing ? 'Syncing… a first sync can take a while.' : `Last sync: ${describePlexSync(d.lastSync)}${d.lastSyncAt ? ` (${new Date(d.lastSyncAt).toLocaleString()})` : ''}`}
          </p>
          {(d.lastSync?.servers ?? []).length > 0 && (
            <ul className="set-list">
              {d.lastSync!.servers!.map((s) => (
                <li key={s.name}>{s.name}: {s.reachable ? `${s.watched ?? 0} watched, ${s.inProgress ?? 0} in progress` : s.error ?? 'not reachable'}</li>
              ))}
            </ul>
          )}
          <div className="set-actions">
            <button type="button" className="btn focusable" disabled={d.syncing || act.sync.isPending} onClick={() => act.sync.mutate()}>Sync now</button>
            <button type="button" className="btn focusable" disabled={act.unlink.isPending} onClick={() => act.unlink.mutate()}>Unlink</button>
          </div>
          <p className="set-note">New history is read every 30 minutes, your Plex servers once a day. Plex passes what Tachyon marks on to your servers that have “Sync my watch state” on.</p>
        </>
      )}
      {old && (
        <p className="set-note">
          From the old Plex server ({old.name || 'your account'}): {old.watched} watched, {old.inProgress} in progress.{' '}
          {old.appliedAt ? 'Brought in.' : old.applied?.error ? old.applied.error : 'Being brought in…'}
        </p>
      )}
    </section>
  );
}
