import { fmtClock } from '../lib/format';

/** Shown over the player while the server is away (a restart or an update): playback picks up at
 *  `atMs` by itself when it's back. */
export function ServerRestarting({ atMs, title, onLeave, live = false, slow = false }: { atMs: number; title: string; onLeave: () => void; live?: boolean; slow?: boolean }) {
  if (slow) {
    return (
      <div className="pl-restarting" role="status" aria-live="polite">
        <div className="pl-restarting-card">
          <span className="pl-restarting-pulse" aria-hidden="true" />
          <h2>Tachyon is slow to answer</h2>
          <p>
            The server is busy right now, so {title || 'this'} is taking longer than usual. It isn't restarting. We keep trying
            and carry on by ourselves{live ? '' : <> from <strong>{fmtClock(atMs)}</strong></>}.
          </p>
          <button type="button" className="btn focusable" onClick={onLeave}>Leave the player</button>
        </div>
      </div>
    );
  }
  return (
    <div className="pl-restarting" role="status" aria-live="polite">
      <div className="pl-restarting-card">
        <span className="pl-restarting-pulse" aria-hidden="true" />
        <h2>Tachyon is restarting</h2>
        <p>
          {live ? (
            <>The server is being updated. As soon as it's back, {title || 'the channel'} comes back on by itself. No need to do anything.</>
          ) : (
            <>
              The server is being updated. As soon as it's back, {title || 'this'} carries on from{' '}
              <strong>{fmtClock(atMs)}</strong>. No need to do anything.
            </>
          )}
        </p>
        <button type="button" className="btn focusable" onClick={onLeave}>Leave the player</button>
      </div>
    </div>
  );
}
