import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { ApiError, mediaUrl } from '../../api/client';
import { duplicateOf, useMatch, useMatchSearch, useMerge, useUnmatch, type EditView } from '../edit';
import { useDebounced, Modal, Field } from '../ui';

/** Fix match: search TMDB, pick the right title, refresh its metadata (locked fields stay). */
export function FixMatchDialog({ id, title, year, kind, matched, onClose }: { id: string; title: string; year: number | null; kind: 'movie' | 'show'; matched: boolean; onClose: () => void }) {
  const [q, setQ] = useState(title);
  const [y, setY] = useState(year ? String(year) : '');
  const dq = useDebounced(q, 350);
  const dy = useDebounced(y, 350);
  const search = useMatchSearch(id, dq.trim(), dy, dq.trim().length > 0);
  const match = useMatch(id);
  const unmatch = useUnmatch(id);
  const merge = useMerge(id);
  const [picked, setPicked] = useState<number | null>(null);
  useEffect(() => setPicked(null), [dq, dy]);

  const noKey = search.error instanceof ApiError && search.error.status === 503;
  const clash = duplicateOf(match.error);
  const choose = (tmdbId: number) => {
    setPicked(tmdbId);
    match.mutate({ tmdbId, kind }, { onSuccess: onClose });
  };

  return (
    <Modal title={`Fix match: ${title}`} onClose={onClose} wide footer={
      <>
        {matched && <button type="button" className="btn focusable" disabled={unmatch.isPending} onClick={() => unmatch.mutate(undefined, { onSuccess: onClose })}>Remove match</button>}
        <button type="button" className="btn focusable" onClick={onClose}>Close</button>
      </>
    }>
      <div className="ed-search">
        <Field label={kind === 'show' ? 'Search TMDB shows' : 'Search TMDB movies'}>
          <input className="ad-input focusable" value={q} onChange={(e) => setQ(e.target.value)} autoFocus />
        </Field>
        <Field label="Year">
          <input className="ad-input focusable ed-year" value={y} inputMode="numeric" placeholder="any" onChange={(e) => setY(e.target.value)} />
        </Field>
      </div>
      {noKey && (
        <p className="ad-hint ed-note" role="alert">
          TMDB is not set up on this server, so there is nothing to search. Add a TMDB API key in <Link to="/admin/settings" className="ai-link">Settings</Link> and restart. You can still edit the details by hand.
        </p>
      )}
      {search.error && !noKey && <p className="ad-err" role="alert">{(search.error as Error).message}</p>}
      {search.isFetching && !search.data && <p className="ad-hint" role="status">Searching...</p>}
      {search.data && search.data.results.length === 0 && <p className="ad-hint ed-note">TMDB has nothing for that. Try fewer words, or no year.</p>}
      {search.data && search.data.results.length > 0 && (
        <ul className="ed-results" aria-label="TMDB results">
          {search.data.results.map((r) => (
            <li key={r.tmdbId}>
              <button type="button" className="ed-result focusable" disabled={match.isPending} onClick={() => choose(r.tmdbId)} aria-label={`Use ${r.title}${r.year ? ` (${r.year})` : ''}`}>
                {r.poster ? <img src={mediaUrl(r.poster) ?? ''} alt="" loading="lazy" /> : <span className="ed-noposter" aria-hidden="true">{r.title.slice(0, 1)}</span>}
                <span className="ed-result-text">
                  <strong>{r.title}</strong>
                  <span className="ad-muted">{r.year ?? 'year unknown'} · TMDB {r.tmdbId}{picked === r.tmdbId && match.isPending ? ' · matching...' : ''}</span>
                  {r.overview && <span className="ed-blurb">{r.overview}</span>}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {clash && (
        <div className="ed-clash" role="alert">
          <p>Another title in the library is already matched to that TMDB title, so they look like the same film or show.</p>
          <button type="button" className="btn btn-primary btn-sm focusable" disabled={merge.isPending} onClick={() => merge.mutate(clash, { onSuccess: onClose })}>Merge this title into it</button>
        </div>
      )}
    </Modal>
  );
}

export type { EditView };
