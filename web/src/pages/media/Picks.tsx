import { ApiError } from '../../api/client';
import { useBookPicks, useMusicPicks } from '../../api/media';
import { musicStatusLabel, useRequestBook, useRequestMusic } from '../../api/requests';
import { Row } from '../../components/Cards';
import { AlbumTile, BookTile } from './MediaCards';

function SuggestedArtist({ mbid, name }: { mbid: string; name: string }) {
  const req = useRequestMusic();
  return (
    <div className="pick-suggest glass-thin">
      <strong>{name}</strong>
      {req.data ? (
        <span className="chip is-static">{musicStatusLabel[req.data.status] ?? 'Requested'}</span>
      ) : (
        <button type="button" className="btn focusable" disabled={req.isPending} onClick={() => req.mutate({ kind: 'artist', mbid, watch: true })}>
          {req.isPending ? 'Requesting…' : 'Request their albums'}
        </button>
      )}
      {req.isError && <span className="req-error" role="alert">{req.error instanceof ApiError ? req.error.message : 'Request failed.'}</span>}
    </div>
  );
}

/** "For you" in a music library: rows of picks, and artists like yours to request. */
export function MusicPicks({ library }: { library: string }) {
  const picks = useMusicPicks(library);
  if (picks.isLoading) return <p className="search-note">Finding picks…</p>;
  if (picks.isError) return <p className="empty" role="alert">Couldn't load picks.</p>;
  const rows = picks.data?.rows ?? [];
  const suggested = picks.data?.suggestedArtists ?? [];
  return (
    <div className="picks">
      {rows.length === 0 && <p className="empty">Play some music and picks for you will show up here.</p>}
      {rows.map((r) => (
        <Row key={r.id} title={r.title} id={r.id} className="row-poster">
          {r.items.map((a) => <AlbumTile key={a.id} album={a} />)}
        </Row>
      ))}
      {suggested.length > 0 && (
        <section className="pick-suggests" aria-labelledby="pick-artists">
          <h2 className="section-title" id="pick-artists">Artists you might like</h2>
          <div className="pick-suggest-list">{suggested.map((s) => <SuggestedArtist key={s.mbid} {...s} />)}</div>
        </section>
      )}
    </div>
  );
}

function SuggestedBook({ work, title, author, cover, kind }: { work: string; title: string; author?: string | null; cover?: string | null; kind?: string }) {
  const req = useRequestBook();
  return (
    <div className="pick-suggest glass-thin">
      <span className="req-poster req-poster-sm" aria-hidden="true">{cover ? <img src={cover} alt="" loading="lazy" /> : null}</span>
      <strong>{title}</strong>
      {author && <span className="req-meta">{author}</span>}
      {req.data ? (
        <span className="chip is-static">{musicStatusLabel[req.data.status] ?? 'Requested'}</span>
      ) : (
        <span className="req-actions">
          {kind !== 'ebook' && <button type="button" className="btn focusable" disabled={req.isPending} onClick={() => req.mutate({ kind: 'audiobook', work })}>Audiobook</button>}
          {kind !== 'audiobook' && <button type="button" className="btn focusable" disabled={req.isPending} onClick={() => req.mutate({ kind: 'ebook', work })}>E-book</button>}
        </span>
      )}
      {req.isError && <span className="req-error" role="alert">{req.error instanceof ApiError ? req.error.message : 'Request failed.'}</span>}
    </div>
  );
}

/** Book picks under Continue in a books library, and books by your authors to request. */
export function BookPicks({ library, kind = '' }: { library: string; kind?: 'audiobook' | 'ebook' | '' }) {
  const picks = useBookPicks(library, kind);
  const rows = picks.data?.rows ?? [];
  const suggested = picks.data?.suggestedBooks ?? [];
  return (
    <>
      {rows.filter((r) => r.id !== 'books-added').map((r) => (
        <Row key={r.id} title={r.title} id={r.id} className="row-poster">
          {r.items.map((b) => <BookTile key={b.id} book={b} />)}
        </Row>
      ))}
      {suggested.length > 0 && (
        <section className="pick-suggests" aria-labelledby="pick-books">
          <h2 className="section-title" id="pick-books">More by authors you read</h2>
          <div className="pick-suggest-list">{suggested.map((s) => <SuggestedBook key={s.work} {...s} kind={kind} />)}</div>
        </section>
      )}
    </>
  );
}
