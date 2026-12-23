import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { fmtBitrate, fmtClock } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useSessions, useStopAllStreams, useStopStream } from '../api';
import { fmtRelative, methodLabel, methodTone, pct } from '../format';
import { Async, Card, Empty, Field, Modal, PageHeader, Pill } from '../ui';
import type { AdminSession } from '../types';

/** Live TV and YouTube streams have no title page and no position. */
const hasTitlePage = (s: AdminSession) => s.kind === 'movie' || s.kind === 'episode';
const KIND_LABEL: Partial<Record<AdminSession['kind'], string>> = { live: 'Live TV', youtube: 'YouTube' };

/** What a viewer is told when the message is left blank (the server's own wording). */
export const STOP_DEFAULT = 'This stream was stopped by the server';

export function SessionTitle({ s }: { s: AdminSession }) {
  if (!hasTitlePage(s)) return <span className="ad-np-title" title={s.title}>{s.title}</span>;
  return (
    <Link to={`/title/${s.titleId}`} className="ad-np-title focusable" title={s.title}>
      {s.title}
    </Link>
  );
}

export function ProgressLine({ s }: { s: AdminSession }) {
  if (!hasTitlePage(s)) return null;
  const p = s.durationMs ? pct(s.positionMs, s.durationMs) : 0;
  return (
    <div className="ad-np-progress">
      <div className="ad-bar is-accent" role="progressbar" aria-label={`Progress of ${s.title}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(p)}><i style={{ width: `${p}%` }} /></div>
      <span>{fmtClock(s.positionMs)}{s.durationMs ? ` / ${fmtClock(s.durationMs)}` : ''}</span>
    </div>
  );
}

/** Asks what to tell the viewer, then stops: one stream, or all of them. */
function StopDialog({ title, lead, confirm, busy, onClose, onStop }: { title: string; lead: string; confirm: string; busy: boolean; onClose: () => void; onStop: (message: string) => void }) {
  const [message, setMessage] = useState('');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onStop(message.trim());
  };
  return (
    <Modal
      title={title}
      onClose={onClose}
      onSubmit={submit}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button type="submit" className="btn btn-danger focusable" disabled={busy}>{busy ? 'Stopping…' : confirm}</button>
        </>
      }
    >
      <p className="ad-confirm-body">{lead}</p>
      <Field label="Message for the viewer (optional)" hint={`Shown on their screen. Left blank, they see “${STOP_DEFAULT}”.`}>
        <textarea className="field ad-textarea" rows={3} maxLength={300} value={message} onChange={(e) => setMessage(e.target.value)} placeholder="Server maintenance, back in 10 minutes" autoFocus />
      </Field>
    </Modal>
  );
}

function SessionCard({ s, onStop }: { s: AdminSession; onStop: (s: AdminSession) => void }) {
  return (
    <li className="ad-np-card">
      <div className="ad-np-top">
        <div className="ad-np-heading">
          <SessionTitle s={s} />
          <span className="ad-np-who">{s.user}{s.profile && s.profile !== s.user ? ` · profile ${s.profile}` : ''}</span>
        </div>
        <div className="ad-np-pills">
          {KIND_LABEL[s.kind] && <Pill tone="muted">{KIND_LABEL[s.kind]}</Pill>}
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
      <div className="ad-np-actions">
        <button type="button" className="btn btn-sm btn-danger focusable" onClick={() => onStop(s)} aria-label={`Stop ${s.title} for ${s.user || 'this viewer'}`}>Stop</button>
      </div>
    </li>
  );
}

export default function NowPlaying() {
  usePageTitle('Now playing');
  const q = useSessions();
  const stop = useStopStream();
  const stopAll = useStopAllStreams();
  const [one, setOne] = useState<AdminSession | null>(null);
  const [all, setAll] = useState(false);
  const count = q.data?.length ?? 0;
  return (
    <>
      <PageHeader
        title="Now Playing"
        subtitle="Everyone streaming from this server right now. Refreshes every 5 seconds."
        actions={count > 0 ? <button type="button" className="btn btn-danger focusable" onClick={() => setAll(true)}>Stop all streams</button> : undefined}
      />
      <Async q={q}>
        {(sessions) =>
          sessions.length === 0 ? (
            <Card><Empty>Nobody is watching right now. Sessions appear here while a client reports progress.</Empty></Card>
          ) : (
            <>
              <p className="ad-count" aria-live="polite">{sessions.length} {sessions.length === 1 ? 'stream' : 'streams'}</p>
              <ul className="ad-np">{sessions.map((s) => <SessionCard key={s.id} s={s} onStop={setOne} />)}</ul>
            </>
          )
        }
      </Async>
      {one && (
        <StopDialog
          title="Stop this stream?"
          lead={`${one.title}${one.user ? `, watched by ${one.user}` : ''}. Their app shows your message and goes back to the title page. Transcodes and live tuners for it are stopped.`}
          confirm="Stop stream"
          busy={stop.isPending}
          onClose={() => setOne(null)}
          onStop={(message) => stop.mutate({ id: one.id, message }, { onSuccess: () => setOne(null), onError: () => setOne(null) })}
        />
      )}
      {all && (
        <StopDialog
          title="Stop all streams?"
          lead={`This ends ${count === 1 ? 'the 1 stream' : `all ${count} streams`} now, for maintenance. Every viewer's app shows your message and goes back to the title page.`}
          confirm="Stop all streams"
          busy={stopAll.isPending}
          onClose={() => setAll(false)}
          onStop={(message) => stopAll.mutate({ message }, { onSuccess: () => setAll(false), onError: () => setAll(false) })}
        />
      )}
    </>
  );
}
