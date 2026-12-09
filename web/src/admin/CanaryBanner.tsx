import { Link } from 'react-router-dom';
import { useCanary } from './api';
import { fmtRelative } from './format';
import { failedProbes } from './health';

/** Shown on the dashboard when the latest health check failed. */
export default function CanaryBanner() {
  const q = useCanary(1);
  const d = q.data;
  const latest = d?.latest;
  if (!d || !latest || latest.ok) return null;
  const failed = failedProbes(latest);
  return (
    <section className="ad-update ad-canary-banner" aria-label="Health check failed" role="status">
      <div className="ad-update-head">
        <div>
          <strong>The latest health check failed</strong>
          <span className="ad-hint"> · {fmtRelative(latest.at)} · {failed.map((p) => p.name).join(', ')}</span>
        </div>
        <div className="ad-head-actions">
          <Link to="/admin/health" className="btn btn-sm focusable">See details</Link>
        </div>
      </div>
    </section>
  );
}
