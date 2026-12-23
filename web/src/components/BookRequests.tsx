import { useState } from 'react';
import { ApiError } from '../api/client';
import { musicStatusLabel, useBookRequestAction, useBookRequests, useBookSearch, useRequestBook, type BookHit, type BookKind, type BookRequest } from '../api/requests';
import { RequestProgress } from './RequestProgress';

const kindLabel: Record<BookKind, string> = { audiobook: 'Audiobook', ebook: 'E-book' };

function errorText(e: unknown, fallback: string) {
  return e instanceof ApiError ? e.message : fallback;
}

function Cover({ url, small }: { url?: string | null; small?: boolean }) {
  return (
    <span className={`req-poster${small ? ' req-poster-sm' : ''}`} aria-hidden="true">
      {url ? <img src={url} alt="" loading="lazy" onError={(e) => { (e.target as HTMLImageElement).style.visibility = 'hidden'; }} /> : null}
    </span>
  );
}

function BookRow({ b, kind }: { b: BookHit; kind: BookKind }) {
  const req = useRequestBook();
  const asked = req.data?.status ?? b.requested;
  return (
    <li className="req-hit">
      <Cover url={b.cover} />
      <div className="req-text">
        <strong>{b.title}</strong>
        <span className="req-meta">{[b.author, b.year].filter(Boolean).join(' · ')}</span>
        <div className="req-actions">
          {b.inLibrary ? (
            <span className="chip is-static">In your library</span>
          ) : asked ? (
            <span className="chip is-static">{musicStatusLabel[asked] ?? 'Requested'}</span>
          ) : (
            <button type="button" className="btn btn-primary focusable" disabled={req.isPending} onClick={() => req.mutate({ kind, work: b.work })}>
              {req.isPending ? 'Requesting…' : `Request ${kindLabel[kind].toLowerCase()}`}
            </button>
          )}
          {req.isError && <span className="req-error" role="alert">{errorText(req.error, 'Request failed.')}</span>}
        </div>
      </div>
    </li>
  );
}

function RequestLine({ r, manage }: { r: BookRequest; manage: boolean }) {
  const act = useBookRequestAction();
  return (
    <li>
      <Cover url={r.cover} small />
      <span className="req-text">
        <strong>{r.title}</strong>
        <span className="req-meta">{[kindLabel[r.kind], r.author, r.year, manage ? r.userName : null, new Date(r.createdAt).toLocaleDateString()].filter(Boolean).join(' · ')}</span>
        {r.detail && !r.progress?.percent && <span className="req-meta">{r.detail}</span>}
        <RequestProgress progress={r.progress} />
      </span>
      <span className={`chip is-static req-status req-${r.status}`}>{musicStatusLabel[r.status] ?? r.status}</span>
      {manage && r.status === 'pending' && (
        <>
          <button type="button" className="btn btn-primary focusable" disabled={act.isPending} onClick={() => act.mutate({ id: r.id, action: 'approve' })}>Approve</button>
          <button type="button" className="btn focusable" disabled={act.isPending} onClick={() => act.mutate({ id: r.id, action: 'decline' })}>Decline</button>
        </>
      )}
      {r.status !== 'available' && (
        <button type="button" className="btn focusable" disabled={act.isPending} onClick={() => act.mutate({ id: r.id, action: 'remove' })} aria-label={`Remove request for ${r.title}`}>Remove</button>
      )}
    </li>
  );
}

/** Books on the Requests page: search Open Library, request an audiobook or e-book, see requests. */
/** Search with the Audiobooks or E-books chip on: books the server doesn't have, to request. */
export function BooksToRequest({ q, kind }: { q: string; kind: BookKind }) {
  const results = useBookSearch(q, kind);
  const books = results.data?.books ?? [];
  if (results.isError) return <p className="search-note" role="alert">{errorText(results.error, 'Couldn’t search for books to request.')}</p>;
  if (books.length === 0) return results.isFetching ? <p className="search-note" role="status">Looking for books to request…</p> : null;
  return (
    <section className="search-missing" aria-labelledby="books-to-request" aria-busy={results.isFetching}>
      <h2 id="books-to-request" className="search-missing-title">Not on the server</h2>
      <ul className="req-list">{books.map((b) => <BookRow key={b.work} b={b} kind={kind} />)}</ul>
    </section>
  );
}

export function BookRequests({ q }: { q: string }) {
  const [kind, setKind] = useState<BookKind>('audiobook');
  const results = useBookSearch(q, kind);
  const mine = useBookRequests('mine');
  const manage = !!mine.data?.canManage;
  const all = useBookRequests(manage ? 'all' : 'mine');
  const waiting = manage ? (all.data?.requests ?? []).filter((r) => r.status === 'pending') : [];
  const books = results.data?.books ?? [];
  return (
    <>
      <div className="chips req-kinds" role="group" aria-label="Which form">
        {(['audiobook', 'ebook'] as const).map((k) => (
          <button key={k} type="button" className={`chip focusable${kind === k ? ' is-on' : ''}`} aria-pressed={kind === k} onClick={() => setKind(k)}>
            {k === 'audiobook' ? 'Audiobooks' : 'E-books'}
          </button>
        ))}
      </div>
      {results.isError && <p className="empty" role="alert">{errorText(results.error, 'Search failed.')}</p>}
      {q.length > 1 && results.data && books.length === 0 && <p className="empty">No matches.</p>}
      {books.length > 0 && <ul className="req-list" aria-busy={results.isFetching}>{books.map((b) => <BookRow key={b.work} b={b} kind={kind} />)}</ul>}
      {waiting.length > 0 && (
        <>
          <h2 className="section-title">Books waiting for approval</h2>
          <ul className="req-mine">{waiting.map((r) => <RequestLine key={r.id} r={r} manage />)}</ul>
        </>
      )}
      <h2 className="section-title">Your book requests</h2>
      {mine.data && mine.data.requests.length === 0 && <p className="empty">No books requested yet. Audiobooks come as M4B when there is one, e-books as EPUB.</p>}
      {(mine.data?.requests.length ?? 0) > 0 && <ul className="req-mine">{mine.data!.requests.map((r) => <RequestLine key={r.id} r={r} manage={manage} />)}</ul>}
    </>
  );
}
