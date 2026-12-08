import { Link } from 'react-router-dom';
import { fmtBitrate, fmtClock } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useSessions } from '../api';
import { fmtRelative, methodLabel, methodTone, pct } from '../format';
import { Async, Card, Empty, PageHeader, Pill } from '../ui';
import type { AdminSession } from '../types';

export function SessionTitle({ s }: { s: AdminSession }) {
  return (
    <Link to={`/title/${s.titleId}`} className="ad-np-title focusable" title={s.title}>
      {s.title}
    </Link>
  );
}

export function ProgressLine({ s }: { s: AdminSession }) {
  const p = s.durationMs ? pct(s.positionMs, s.durationMs) : 0;
  return (
    <div className="ad-np-progress">
      <div className="ad-bar is-accent" role="progressbar" aria-label={`Progress of ${s.title}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(p)}><i style={{ width: `${p}%` }} /></div>
      <span>{fmtClock(s.positionMs)}{s.durationMs ? ` / ${fmtClock(s.durationMs)}` : ''}</span>
    </div>
  );
}

function SessionCard({ s }: { s: AdminSession }) {
  return (
    <li className="ad-np-card">
      <div className="ad-np-top">
        <div className="ad-np-heading">
          <SessionTitle s={s} />
          <span className="ad-np-who">{s.user}{s.profile && s.profile !== s.user ? ` · profile ${s.profile}` : ''}</span>
        </div>
        <div className="ad-np-pills">
          <Pill tone={s.state === 'playing' ? 'accent' : 'muted'}>{s.state === 'playing' ? 'Playing' : 'Paused'}</Pill>
          <Pill tone={methodTone(s.method)}>{methodLabel(s.method)}</Pill>
        </div>
      </div>
      <ProgressLine s={s} />
      <dl className="ad-kv ad-kv-grid">
        <div><dt>Client</dt><dd>{s.client || 'Unknown'}</dd></div>
        <div><dt>Address</dt><dd>{s.ip ?? '—'}</dd></div>
        <div><dt>Bitrate</dt><dd>{fmtBitrate(s.bitrateKbps) || '—'}</dd></div>
        <div><dt>Source</dt><dd>{s.sourceLabel || '—'}</dd></div>
        <div><dt>Started</dt><dd>{fmtRelative(s.startedAt)}</dd></div>
        <div><dt>Last update</dt><dd>{s.lastSeenSecs < 5 ? 'just now' : `${s.lastSeenSecs} s ago`}</dd></div>
      </dl>
    </li>
  );
}

export default function NowPlaying() {
  usePageTitle('Now playing');
  const q = useSessions();
  return (
    <>
      <PageHeader title="Now Playing" subtitle="Everyone streaming from this server right now. Refreshes every 5 seconds." />
      <Async q={q}>
        {(sessions) =>
          sessions.length === 0 ? (
            <Card><Empty>Nobody is watching right now. Sessions appear here while a client reports progress.</Empty></Card>
          ) : (
            <>
              <p className="ad-count" aria-live="polite">{sessions.length} {sessions.length === 1 ? 'stream' : 'streams'}</p>
              <ul className="ad-np">{sessions.map((s) => <SessionCard key={s.id} s={s} />)}</ul>
            </>
          )
        }
      </Async>
    </>
  );
}
