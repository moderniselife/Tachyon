import { useState } from 'react';
import { ApiError } from '../api/client';
import { useCreateRequest, useShowSeasons, type RequestHit } from '../api/requests';
import { SeasonChecklist } from './Missing';
import { RequestStrip } from './RequestStrip';

export function RequestRow({ h, canRequest }: { h: RequestHit; canRequest: boolean }) {
  const create = useCreateRequest();
  const [open, setOpen] = useState(false);
  const show = h.mediaType === 'tv';
  const seasons = useShowSeasons(h.tmdbId, show && open);
  const requested = create.isSuccess || h.status === 'pending' || h.status === 'processing';
  return (
    <li className="req-hit">
      <span className="req-poster" aria-hidden="true">{h.poster ? <img src={h.poster} alt="" loading="lazy" /> : null}</span>
      <div className="req-text">
        <strong>{h.title}</strong>
        <span className="req-meta">{[h.year, show ? 'Series' : 'Film'].filter(Boolean).join(' · ')}</span>
        {h.overview && <p className="req-overview">{h.overview}</p>}
        <div className="req-actions">
          {h.status === 'partial' && <span className="chip is-static">Partly here</span>}
          {requested ? (
            <span className="chip is-static">Requested</span>
          ) : canRequest && !show ? (
            <button type="button" className="btn btn-primary focusable" disabled={create.isPending} onClick={() => create.mutate({ mediaType: 'movie', tmdbId: h.tmdbId })}>
              {create.isPending ? 'Requesting…' : 'Request'}
            </button>
          ) : canRequest ? (
            <button type="button" className="btn btn-primary focusable" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
              {open ? 'Close' : 'Request'}
            </button>
          ) : null}
          {create.isError && <span className="req-error" role="alert">{create.error instanceof ApiError ? create.error.message : 'Request failed.'}</span>}
        </div>
        <RequestStrip mediaType={h.mediaType} tmdbId={h.tmdbId} enabled={h.status !== 'none' || create.isSuccess} />
        {show && open && !requested && (
          <>
            {seasons.isPending && <p className="req-meta">Loading seasons…</p>}
            {seasons.isError && <p className="req-error" role="alert">Couldn’t load seasons.</p>}
            {seasons.data && <SeasonChecklist report={seasons.data} />}
          </>
        )}
      </div>
    </li>
  );
}

/** Search results the library doesn't have: matching titles from TMDB, with Request buttons where allowed. */
export function NotInLibrary({ items, canRequest, pending, failed }: { items: RequestHit[]; canRequest: boolean; pending: boolean; failed: boolean }) {
  if (!pending && !failed && items.length === 0) return null;
  return (
    <section className="search-missing" aria-labelledby="not-in-library" aria-busy={pending}>
      <h2 id="not-in-library" className="search-missing-title">Not in your library</h2>
      {pending && <p className="search-note" role="status">Looking for more…</p>}
      {failed && <p className="search-note" role="status">Couldn’t reach TMDB.</p>}
      {items.length > 0 && <ul className="req-list">{items.map((h) => <RequestRow key={`${h.mediaType}-${h.tmdbId}`} h={h} canRequest={canRequest} />)}</ul>}
    </section>
  );
}
