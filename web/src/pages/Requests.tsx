import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { ApiError } from '../api/client';
import { requestParts, statusLabel, useCancelRequest, useCreateRequest, useMissing, useMyRequests, useRequestSearch, useRequestsMe, useRequestsStatus, type RequestHit } from '../api/requests';
import { tmdbHref } from '../api/tmdb';
import { RequestQueue } from '../components/RequestQueue';
import { RequestStrip } from '../components/RequestStrip';
import { lifecycleLabel, lifecycleOf, quotaBlocks, quotaLines } from '../lib/requestFlow';
import { IconSearch } from '../components/Icons';
import { MusicRequests } from '../components/MusicRequests';
import { BookRequests } from '../components/BookRequests';
import { SeasonChecklist } from '../components/Missing';
import { usePageTitle } from '../lib/usePageTitle';
import { RequestProgress } from '../components/RequestProgress';

function Hit({ h, canRequest, blocked }: { h: RequestHit; canRequest: boolean; blocked: boolean }) {
  const create = useCreateRequest();
  const [error, setError] = useState<string | null>(null);
  const done = create.isSuccess || h.status !== 'none';
  // A show the library has may still lack seasons or episodes.
  const gaps = useMissing(h.titleId ?? undefined, h.mediaType === 'tv' && !!h.titleId && canRequest);
  const partly = (gaps.data?.seasons ?? []).some((s) => s.missing.length > 0);
  return (
    <li className="req-hit">
      <span className="req-poster" aria-hidden="true">{h.poster ? <img src={h.poster} alt="" loading="lazy" /> : null}</span>
      <div className="req-text">
        <strong>{h.titleId ? h.title : <Link to={tmdbHref(h.mediaType, h.tmdbId)} className="focusable">{h.title}</Link>}</strong>
        <span className="req-meta">{[h.year, h.mediaType === 'tv' ? 'Series' : 'Film'].filter(Boolean).join(' · ')}</span>
        {h.overview && <p className="req-overview">{h.overview}</p>}
        <div className="req-actions">
          {h.titleId ? (
            <>
              <Link className="btn focusable" to={`/title/${h.titleId}`}>Watch now</Link>
              {partly && <span className="chip is-static">Partly here</span>}
            </>
          ) : done ? (
            <span className="chip is-static">{create.isSuccess ? 'Requested' : statusLabel[h.status]}</span>
          ) : canRequest && blocked ? (
            <span className="chip is-static">Request limit reached</span>
          ) : canRequest ? (
            <button
              type="button"
              className="btn btn-primary focusable"
              disabled={create.isPending}
              onClick={() => {
                setError(null);
                create.mutate({ mediaType: h.mediaType, tmdbId: h.tmdbId }, { onError: (e) => setError(e instanceof ApiError ? e.message : 'Request failed.') });
              }}
            >
              {create.isPending ? 'Requesting…' : h.mediaType === 'tv' ? 'Request all seasons' : 'Request'}
            </button>
          ) : null}
          {error && <span className="req-error" role="alert">{error}</span>}
        </div>
        <RequestStrip mediaType={h.mediaType} tmdbId={h.tmdbId} enabled={h.status !== 'none' || create.isSuccess} />
        {partly && gaps.data && <SeasonChecklist report={gaps.data} />}
      </div>
    </li>
  );
}

export default function Requests() {
  usePageTitle('Requests');
  const [params, setParams] = useSearchParams();
  const urlQ = params.get('q') ?? '';
  const kindParam = params.get('kind');
  const music = kindParam === 'music';
  const books = kindParam === 'books';
  const [value, setValue] = useState(urlQ);
  const [q, setQ] = useState(urlQ);
  const status = useRequestsStatus();
  const enabled = !!status.data?.enabled;
  const results = useRequestSearch(q, enabled);
  const mine = useMyRequests();
  const cancel = useCancelRequest();
  const me = useRequestsMe();
  const lines = quotaLines(me.data?.quota);

  useEffect(() => {
    const t = setTimeout(() => {
      setQ(value.trim());
      const next: Record<string, string> = {};
      if (value.trim()) next.q = value.trim();
      const k = params.get('kind');
      if (k === 'music' || k === 'books') next.kind = k;
      setParams(next, { replace: true });
    }, 300);
    return () => clearTimeout(t);
  }, [value]); // eslint-disable-line react-hooks/exhaustive-deps

  if (status.data && !enabled) {
    return (
      <div className="search-page">
        <header className="lib-head"><div className="lib-title"><h1>Requests</h1></div></header>
        <p className="empty">Requests aren’t set up on this server. An admin can connect Seerr under Admin → Requests.</p>
      </div>
    );
  }
  const items = results.data?.items ?? [];
  const setKind = (k: '' | 'music' | 'books') => {
    const next: Record<string, string> = {};
    if (q) next.q = q;
    if (k) next.kind = k;
    setParams(next, { replace: true });
  };
  const filmsAndSeries = (
      <>
      {status.data && !status.data.canRequest && <p className="search-note">This profile can browse but can’t request.</p>}
      {lines.length > 0 && <p className="search-note req-quota" role="status">{lines.join(' · ')}</p>}
      {results.isError && <p className="empty" role="alert">{results.error instanceof ApiError ? results.error.message : 'Search failed.'}</p>}
      {q.length > 1 && results.data && items.length === 0 && <p className="empty">No matches.</p>}
      {items.length > 0 && <ul className="req-list" aria-busy={results.isFetching}>{items.map((h) => <Hit key={`${h.mediaType}-${h.tmdbId}`} h={h} canRequest={!!status.data?.canRequest} blocked={quotaBlocks(h.mediaType === 'movie' ? me.data?.quota.movie : me.data?.quota.tv)} />)}</ul>}

      {me.data?.canManage && <RequestQueue />}
      {(me.data?.canReportIssues || me.data?.canManageIssues) && <p className="search-note"><Link to="/issues">Reported issues</Link></p>}

      <h2 className="section-title">Your requests</h2>
      {mine.data && mine.data.items.length === 0 && <p className="empty">Nothing requested yet.</p>}
      {mine.data && mine.data.items.length > 0 && (
        <ul className="req-mine">
          {mine.data.items.map((r) => (
            <li key={r.id}>
              <span className="req-poster req-poster-sm" aria-hidden="true">{r.poster ? <img src={r.poster} alt="" loading="lazy" /> : null}</span>
              <span className="req-text"><strong>{r.titleId ? r.title : <Link to={tmdbHref(r.mediaType, r.tmdbId)} className="focusable">{r.title}</Link>}</strong><span className="req-meta">{[r.year, r.mediaType === 'tv' ? 'Series' : 'Film', requestParts(r), new Date(r.createdAt).toLocaleDateString()].filter(Boolean).join(' · ')}</span>{r.declineReason && <span className="req-meta">Declined: {r.declineReason}</span>}<RequestProgress progress={r.progress} /></span>
              <span className={`chip is-static req-status req-${r.status}`}>{lifecycleLabel[r.lifecycle ?? lifecycleOf(r.status)] ?? statusLabel[r.status]}</span>
              {r.titleId && <Link className="btn focusable" to={`/title/${r.titleId}`}>Watch</Link>}
              {(!r.titleId || r.status !== 'available') && (
                <button type="button" className="btn focusable" disabled={cancel.isPending} onClick={() => cancel.mutate(r.id)} aria-label={`Remove request for ${r.title}`}>Remove</button>
              )}
            </li>
          ))}
        </ul>
      )}
      </>
  );
  const prompt = music ? 'Find an artist or album to request' : books ? 'Find a book to request' : 'Find a film or series to request';
  return (
    <div className="search-page">
      <header className="lib-head"><div className="lib-title"><h1>Requests</h1></div></header>
      {(status.data?.music || status.data?.books) && (
        <div className="chips req-kinds" role="group" aria-label="What to request">
          <button type="button" className={`chip focusable${music || books ? '' : ' is-on'}`} aria-pressed={!music && !books} onClick={() => setKind('')}>Films &amp; series</button>
          {status.data?.music && <button type="button" className={`chip focusable${music ? ' is-on' : ''}`} aria-pressed={music} onClick={() => setKind('music')}>Music</button>}
          {status.data?.books && <button type="button" className={`chip focusable${books ? ' is-on' : ''}`} aria-pressed={books} onClick={() => setKind('books')}>Books</button>}
        </div>
      )}
      <form className="searchbox searchbox-page searchbox-own" role="search" onSubmit={(e) => e.preventDefault()}>
        <IconSearch size={20} />
        <label className="sr-only" htmlFor="req-search">{prompt}</label>
        <input id="req-search" type="search" placeholder={prompt} value={value} onChange={(e) => setValue(e.target.value)} autoComplete="off" autoFocus={!urlQ} />
      </form>
      {music && status.data?.music ? <MusicRequests q={q} /> : books && status.data?.books ? <BookRequests q={q} /> : filmsAndSeries}
    </div>
  );
}
