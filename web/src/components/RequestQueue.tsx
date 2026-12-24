import { useMemo, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Link } from 'react-router-dom';
import { api, ApiError } from '../api/client';
import { requestParts, skippable, useBulkDecide, useDecide, useEditRequest, useMyRequests, type MediaRequest } from '../api/requests';
import { bulkActions, declineBody, lifecycleLabel, lifecycleOf, parseSeasons } from '../lib/requestFlow';
import { RequestProgress } from './RequestProgress';

function Row({ r, picked, onPick }: { r: MediaRequest; picked: boolean; onPick: (on: boolean) => void }) {
  const decide = useDecide();
  const edit = useEditRequest();
  const qc = useQueryClient();
  const first = useMutation({ mutationFn: () => api.post(`/requests/${r.id}/first`, {}), onSuccess: () => qc.invalidateQueries({ queryKey: ['requests'] }) });
  const [declining, setDeclining] = useState(false);
  const [reason, setReason] = useState('');
  const [editing, setEditing] = useState(false);
  const [seasons, setSeasons] = useState((r.seasons ?? []).join(', '));
  const [error, setError] = useState<string | null>(null);
  const fail = (e: unknown) => setError(e instanceof ApiError ? e.message : 'That didn’t work.');
  const life = r.lifecycle ?? lifecycleOf(r.status);
  const native = r.backend === 'native';
  return (
    <li className="req-q-row">
      <input type="checkbox" className="req-q-pick focusable" checked={picked} onChange={(e) => onPick(e.target.checked)} aria-label={`Select ${r.title}`} disabled={!native} />
      <span className="req-poster req-poster-sm" aria-hidden="true">{r.poster ? <img src={r.poster} alt="" loading="lazy" /> : null}</span>
      <span className="req-text">
        <strong>{r.title}</strong>
        <span className="req-meta">{[r.year, r.mediaType === 'tv' ? 'Series' : 'Film', requestParts(r), `Requested by ${r.user}`, new Date(r.createdAt).toLocaleDateString()].filter(Boolean).join(' · ')}</span>
        {r.declineReason && <span className="req-meta">Declined: {r.declineReason}</span>}
        {r.detail && life === 'failed' && <span className="req-meta">{r.detail}</span>}
        <RequestProgress progress={r.progress} />
      </span>
      <span className={`chip is-static req-status req-${r.status}`}>{lifecycleLabel[life]}</span>
      {native && !declining && !editing && (
        <span className="req-q-actions">
          {(r.status === 'pending' || r.status === 'declined') && (
            <button type="button" className="btn btn-sm btn-primary focusable" disabled={decide.isPending} onClick={() => decide.mutate({ id: r.id, action: 'approve' }, { onError: fail })}>Approve</button>
          )}
          {r.status !== 'declined' && r.status !== 'available' && <button type="button" className="btn btn-sm focusable" onClick={() => setDeclining(true)}>Decline</button>}
          {r.canRetry && <button type="button" className="btn btn-sm focusable" disabled={decide.isPending} onClick={() => decide.mutate({ id: r.id, action: 'retry' }, { onError: fail })}>Try again</button>}
          {skippable(r) && <button type="button" className="btn btn-sm focusable" disabled={first.isPending} onClick={() => first.mutate(undefined, { onError: fail })}>Skip the queue</button>}
          {r.mediaType === 'tv' && r.status !== 'declined' && r.status !== 'available' && <button type="button" className="btn btn-sm focusable" onClick={() => setEditing(true)}>Edit seasons</button>}
          {r.titleId && <Link className="btn btn-sm focusable" to={`/title/${r.titleId}`}>Open</Link>}
        </span>
      )}
      {declining && (
        <form
          className="req-decline"
          onSubmit={(e) => {
            e.preventDefault();
            decide.mutate({ id: r.id, action: 'decline', ...declineBody(reason) }, { onSuccess: () => setDeclining(false), onError: fail });
          }}
        >
          <input className="input" aria-label={`Reason for declining ${r.title} (optional)`} placeholder="Reason (optional)" value={reason} onChange={(e) => setReason(e.target.value)} maxLength={500} autoFocus />
          <button type="submit" className="btn btn-sm btn-primary focusable" disabled={decide.isPending}>Decline</button>
          <button type="button" className="btn btn-sm focusable" onClick={() => setDeclining(false)}>Cancel</button>
        </form>
      )}
      {editing && (
        <form
          className="req-decline"
          onSubmit={(e) => {
            e.preventDefault();
            const list = parseSeasons(seasons);
            if (!list) return setError('Enter season numbers like 1, 2, 4.');
            setError(null);
            edit.mutate({ id: r.id, seasons: list }, { onSuccess: () => setEditing(false), onError: fail });
          }}
        >
          <input className="input" aria-label={`Seasons of ${r.title}`} placeholder="Seasons, like 1, 2, 4" value={seasons} onChange={(e) => setSeasons(e.target.value)} autoFocus />
          <button type="submit" className="btn btn-sm btn-primary focusable" disabled={edit.isPending}>Save</button>
          <button type="button" className="btn btn-sm focusable" onClick={() => setEditing(false)}>Cancel</button>
        </form>
      )}
      {error && <span className="req-error" role="alert">{error}</span>}
    </li>
  );
}

/** The approval queue for people who manage requests: pending first, with bulk approve and decline. */
export function RequestQueue() {
  const all = useMyRequests('all');
  const bulk = useBulkDecide();
  const [picked, setPicked] = useState<string[]>([]);
  const [declining, setDeclining] = useState(false);
  const [reason, setReason] = useState('');
  const [note, setNote] = useState<string | null>(null);
  const items = useMemo(() => (all.data?.items ?? []).filter((r) => r.backend === 'native' && r.status !== 'available'), [all.data]);
  const chosen = items.filter((r) => picked.includes(r.id));
  const can = bulkActions(chosen);
  const run = (action: 'approve' | 'decline' | 'retry') =>
    bulk.mutate(
      { ids: chosen.map((r) => r.id), action, ...(action === 'decline' ? declineBody(reason) : {}) },
      {
        onSuccess: (v) => {
          setPicked([]);
          setDeclining(false);
          setReason('');
          setNote(v.failed.length ? `${v.done.length} updated, ${v.failed.length} couldn’t be changed.` : `${v.done.length} updated.`);
        },
        onError: (e) => setNote(e instanceof ApiError ? e.message : 'That didn’t work.'),
      },
    );
  if (!all.data || items.length === 0) return null;
  const pending = items.filter((r) => r.status === 'pending').length;
  return (
    <section className="req-queue" aria-labelledby="req-queue-title">
      <h2 id="req-queue-title" className="section-title">{pending > 0 ? `Needs approval (${pending})` : 'All requests'}</h2>
      <div className="req-q-bar">
        <label className="req-q-all">
          <input type="checkbox" className="focusable" checked={picked.length === items.length} onChange={(e) => setPicked(e.target.checked ? items.map((r) => r.id) : [])} />
          <span>Select all</span>
        </label>
        <button type="button" className="btn btn-sm btn-primary focusable" disabled={!can.approve || bulk.isPending} onClick={() => run('approve')}>Approve</button>
        <button type="button" className="btn btn-sm focusable" disabled={!can.decline || bulk.isPending} onClick={() => setDeclining((v) => !v)}>Decline…</button>
        <button type="button" className="btn btn-sm focusable" disabled={!can.retry || bulk.isPending} onClick={() => run('retry')}>Try again</button>
        {note && <span className="req-meta" role="status">{note}</span>}
      </div>
      {declining && can.decline && (
        <form className="req-decline" onSubmit={(e) => { e.preventDefault(); run('decline'); }}>
          <input className="input" aria-label="Reason for declining (optional)" placeholder="Reason (optional)" value={reason} onChange={(e) => setReason(e.target.value)} maxLength={500} autoFocus />
          <button type="submit" className="btn btn-sm btn-primary focusable" disabled={bulk.isPending}>Decline {chosen.length}</button>
        </form>
      )}
      <ul className="req-mine req-q">{items.map((r) => <Row key={r.id} r={r} picked={picked.includes(r.id)} onPick={(on) => setPicked((p) => (on ? [...p, r.id] : p.filter((x) => x !== r.id)))} />)}</ul>
    </section>
  );
}
