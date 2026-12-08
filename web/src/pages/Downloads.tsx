import { Link } from 'react-router-dom';
import { daysLeft, isActive, QUALITIES, saveTarget, stateLabel, useDeleteDownload, useDownloads, type Download } from '../api/downloads';
import { Art } from '../components/Art';
import { IconDownload } from '../components/Icons';
import { fmtBytes, fmtDuration } from '../lib/format';
import { usePageTitle } from '../lib/usePageTitle';

function Row({ d }: { d: Download }) {
  const del = useDeleteDownload();
  const target = saveTarget(d);
  const left = daysLeft(d);
  const size = d.sizeBytes ?? d.estimatedBytes;
  const upgraded = d.requestedQuality !== d.quality;
  return (
    <li className="dl-row">
      <Link to={`/title/${d.titleId}`} className="dl-art focusable" aria-label={`Open ${d.title}`}>
        {d.art && <Art art={d.art} variant="poster" showTitle={false} width={200} />}
      </Link>
      <div className="dl-text">
        <strong>{d.title}</strong>
        {d.subtitle && <span className="dl-sub">{d.subtitle}</span>}
        <span className="dl-meta">
          {[QUALITIES[d.quality].label + (upgraded ? ' (original not playable here)' : ''), size ? `${d.state === 'ready' ? '' : '~'}${fmtBytes(size, 1)}` : '', d.durationMs ? fmtDuration(d.durationMs) : '', d.subtitles.length ? `${d.subtitles.length} subtitle${d.subtitles.length > 1 ? 's' : ''}` : '']
            .filter(Boolean)
            .join(' · ')}
        </span>
        <span className={`dl-state is-${d.state}`} role={d.state === 'failed' ? 'alert' : undefined}>{stateLabel(d)}</span>
        {isActive(d) && (
          <progress className="dl-bar" max={100} value={Math.round(d.progress * 100)} aria-label={`${d.title} progress`} />
        )}
        {left !== null && d.state === 'ready' && <span className="dl-meta">{left === 0 ? 'May be removed from the server any time' : `Kept on the server for ${left} more day${left > 1 ? 's' : ''} unless you fetch it`}</span>}
      </div>
      <div className="dl-actions">
        {target && <a className="btn btn-primary focusable" href={target.href} download={target.filename}><IconDownload size={20} />Save file</a>}
        <button type="button" className="btn focusable" disabled={del.isPending} onClick={() => del.mutate(d.id)}>{isActive(d) ? 'Cancel' : 'Remove'}</button>
      </div>
    </li>
  );
}

export default function Downloads() {
  usePageTitle('Downloads');
  const { data, isLoading, isError, error } = useDownloads();
  return (
    <div className="page dl-page">
      <h1 className="page-h1">Downloads</h1>
      <p className="dl-intro">Files the server prepared for offline viewing. Save one to this device, or use the Tachyon app on your phone or tablet to keep them for the plane.</p>
      {isLoading && <p className="empty" aria-busy="true">Loading…</p>}
      {isError && <p className="empty" role="alert">{(error as Error).message || "Couldn't load your downloads."}</p>}
      {data && data.length === 0 && <p className="empty">Nothing here yet. Use Download on a film or episode.</p>}
      {data && data.length > 0 && <ul className="dl-list">{data.map((d) => <Row key={d.id} d={d} />)}</ul>}
    </div>
  );
}
