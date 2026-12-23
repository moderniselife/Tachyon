import { episodesLine, progressLine, type RequestProgress as Progress } from '../lib/requestFlow';

/** The bar and words under a request that is on its way: state, percentage, speed, time left, episodes in. */
export function RequestProgress({ progress }: { progress?: Progress | null }) {
  if (!progress || progress.state === 'available' || progress.state === 'waiting') return null;
  const episodes = episodesLine(progress);
  const moving = progress.state === 'sent' || progress.state === 'queued' || progress.state === 'downloading' || progress.state === 'copying';
  if (!moving && !episodes) return null;
  const pct = progress.percent == null ? null : Math.max(0, Math.min(100, progress.percent));
  return (
    <span className="req-progress">
      {moving && (
        <>
          {pct != null && (
            <span className="req-bar" role="progressbar" aria-label={progress.label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct)}>
              <span className={`req-bar-fill req-bar-${progress.state}`} style={{ width: `${pct}%` }} />
            </span>
          )}
          <span className="req-meta">{progressLine(progress)}</span>
        </>
      )}
      {episodes && <span className="req-meta">{episodes}</span>}
    </span>
  );
}
