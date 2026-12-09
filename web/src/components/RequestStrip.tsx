import { useState } from 'react';
import { ApiError } from '../api/client';
import { useDecide, useLibraryTitleRequests, useTitleRequests, type TitleRequest } from '../api/requests';
import { lifecycleLabel, lifecycleTone, requestChip, declineBody } from '../lib/requestFlow';

function Line({ r }: { r: TitleRequest }) {
  const decide = useDecide();
  const [declining, setDeclining] = useState(false);
  const [reason, setReason] = useState('');
  const err = decide.error instanceof ApiError ? decide.error.message : decide.isError ? 'That didn’t work.' : null;
  return (
    <li className="req-strip-line">
      <span className={`chip is-static req-state req-tone-${lifecycleTone(r.lifecycle)}`}>{lifecycleLabel[r.lifecycle]}</span>
      {r.requestedBy && <span className="req-by">{requestChip({ lifecycle: r.lifecycle, requestedBy: r.requestedBy, mine: r.mine }).split(' · ')[0]}</span>}
      {r.canDecide && !declining && (
        <>
          <button type="button" className="btn btn-sm btn-primary focusable" disabled={decide.isPending} onClick={() => decide.mutate({ id: r.id, action: 'approve' })}>Approve</button>
          <button type="button" className="btn btn-sm focusable" onClick={() => setDeclining(true)}>Decline</button>
        </>
      )}
      {r.canDecide && declining && (
        <form
          className="req-decline"
          onSubmit={(e) => {
            e.preventDefault();
            decide.mutate({ id: r.id, action: 'decline', ...declineBody(reason) }, { onSuccess: () => setDeclining(false) });
          }}
        >
          <label className="sr-only" htmlFor={`why-${r.id}`}>Reason (optional)</label>
          <input id={`why-${r.id}`} className="input" placeholder="Reason (optional)" value={reason} onChange={(e) => setReason(e.target.value)} maxLength={500} autoFocus />
          <button type="submit" className="btn btn-sm btn-primary focusable" disabled={decide.isPending}>Decline</button>
          <button type="button" className="btn btn-sm focusable" onClick={() => setDeclining(false)}>Cancel</button>
        </form>
      )}
      {err && <span className="req-error" role="alert">{err}</span>}
    </li>
  );
}

/** The state of a title's open requests: chips for everyone, "Requested by" and Approve / Decline for admins. */
export function RequestStrip({ mediaType, tmdbId, enabled = true }: { mediaType: 'movie' | 'tv'; tmdbId: number | null | undefined; enabled?: boolean }) {
  const q = useTitleRequests(mediaType, tmdbId, enabled);
  return <Lines items={q.data?.items ?? []} />;
}

/** The same for a title in the library, by its id. */
export function LibraryRequestStrip({ titleId, enabled = true }: { titleId: string; enabled?: boolean }) {
  const q = useLibraryTitleRequests(titleId, enabled);
  return <Lines items={q.data?.items ?? []} />;
}

function Lines({ items }: { items: TitleRequest[] }) {
  if (items.length === 0) return null;
  return <ul className="req-strip" aria-label="Requests for this title">{items.map((r) => <Line key={r.id} r={r} />)}</ul>;
}
