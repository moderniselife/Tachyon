import { Link } from 'react-router-dom';
import type { RequestHit } from '../api/requests';
import { tmdbHref } from '../api/tmdb';

export function RequestRow({ h }: { h: RequestHit }) {
  const show = h.mediaType === 'tv';
  const requested = h.status === 'pending' || h.status === 'processing';
  return (
    <li className="req-hit">
      <Link to={tmdbHref(h.mediaType, h.tmdbId)} className="req-poster focusable" aria-label={`${h.title}: details`}>{h.poster ? <img src={h.poster} alt="" loading="lazy" /> : null}</Link>
      <div className="req-text">
        <strong><Link to={tmdbHref(h.mediaType, h.tmdbId)} className="focusable">{h.title}</Link></strong>
        <span className="req-meta">{[h.year, show ? 'Series' : 'Film'].filter(Boolean).join(' · ')}</span>
        {h.overview && <p className="req-overview">{h.overview}</p>}
        <div className="req-actions">
          {h.status === 'partial' && <span className="chip is-static">Partly here</span>}
          {requested && <span className="chip is-static">Requested</span>}
          <Link to={tmdbHref(h.mediaType, h.tmdbId)} className="btn btn-primary focusable">{requested ? 'See details' : 'Details and request'}</Link>
        </div>
      </div>
    </li>
  );
}

/** Search results the library doesn't have: matching titles from TMDB, with Request buttons where allowed. */
export function NotInLibrary({ items, pending, failed }: { items: RequestHit[]; pending: boolean; failed: boolean }) {
  if (!pending && !failed && items.length === 0) return null;
  return (
    <section className="search-missing" aria-labelledby="not-in-library" aria-busy={pending}>
      <h2 id="not-in-library" className="search-missing-title">Not in your library</h2>
      {pending && <p className="search-note" role="status">Looking for more…</p>}
      {failed && <p className="search-note" role="status">Couldn’t reach TMDB.</p>}
      {items.length > 0 && <ul className="req-list">{items.map((h) => <RequestRow key={`${h.mediaType}-${h.tmdbId}`} h={h} />)}</ul>}
    </section>
  );
}
