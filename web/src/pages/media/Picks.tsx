import '../../styles/musicrequest.css';
import { useState } from 'react';
import { ApiError } from '../../api/client';
import type { AlbumCard, BookCard } from '../../api/types';
import { useBookPicks, useMusicPicks, type BookPicks, type MusicPicks, type WantedItem, type WantedRow } from '../../api/media';
import { Link } from 'react-router-dom';
import { musicArtistHref, musicStatusLabel, useRequestBook, useRequestMusic } from '../../api/requests';
import { Row } from '../../components/Cards';
import { Art } from '../../components/Art';
import { AlbumTile, BookTile } from './MediaCards';

/** An artist or book the server doesn't have: its picture, then a Request button (a tap on the
 *  picture itself never sends a request). */
export function WantedCard({ item, media }: { item: WantedItem; media: DiscoverMedia }) {
  const music = useRequestMusic();
  const book = useRequestBook();
  const artist = item.kind === 'artist';
  const req = artist ? music : book;
  const bookKind = media === 'ebook' ? 'ebook' : 'audiobook';
  const ask = () => (artist ? music.mutate({ kind: 'artist', mbid: item.id, watch: true }) : book.mutate({ kind: bookKind, work: item.id }));
  // the page already says which (Music, Audiobooks or E-books), so the button just says Request
  const label = 'Request';
  const what = artist ? 'their albums' : bookKind === 'ebook' ? 'the e-book' : 'the audiobook';
  const status = req.data?.status ?? item.requested ?? null;
  return (
    <div className={`card card-poster has-caption wanted-card${artist ? ' card-square card-artist' : ''}`}>
      {artist ? (
        // an artist's picture and name open their page: songs, albums and singles to request
        <Link to={musicArtistHref(item.id)} className="wanted-open focusable" aria-label={`${item.title}: songs and albums`}>
          <Art art={{ poster: item.image ?? null, backdrop: null, thumb: null, bg: '#1c1f27', ink: '#f2f3f5' }} variant="poster" title={item.title} className="card-art" titleClassName="card-art-title" width={360} />
          <span className="card-name">{item.title}</span>
        </Link>
      ) : (
        <>
          <Art art={{ poster: item.image ?? null, backdrop: null, thumb: null, bg: '#1c1f27', ink: '#f2f3f5' }} variant="poster" title={item.title} className="card-art" titleClassName="card-art-title" width={360} />
          <span className="card-name">{item.title}</span>
        </>
      )}
      {item.subtitle && <span className="card-sub">{item.subtitle}</span>}
      {status ? (
        <span className="chip is-static wanted-state">{musicStatusLabel[status] ?? 'Requested'}</span>
      ) : (
        <button type="button" className="btn btn-sm focusable wanted-ask" disabled={req.isPending} onClick={ask} aria-label={`Request ${what}: ${item.title}`}>
          {req.isPending ? 'Requesting…' : label}
        </button>
      )}
      {req.isError && <span className="req-error" role="alert">{req.error instanceof ApiError ? req.error.message : 'Request failed.'}</span>}
    </div>
  );
}

function WantedRowView({ row, media }: { row: WantedRow; media: DiscoverMedia }) {
  return (
    <Row title={row.title} id={row.id} className={`row-poster row-wanted${media === 'music' ? ' row-square' : ''}`}>
      {row.items.map((it) => <WantedCard key={`${it.kind}-${it.id}`} item={it} media={media} />)}
    </Row>
  );
}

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

type DiscoverMedia = 'music' | 'audiobook' | 'ebook';

/** Discover's page for music, audiobooks or e-books: genre chips, tonight's pick, rows, and things to request. */
export function MediaDiscover({ media }: { media: DiscoverMedia }) {
  const [genre, setGenre] = useState('');
  const [pick, setPick] = useState(0);
  const music = media === 'music';
  const m = useMusicPicks('', music ? genre : '', pick, music);
  const b = useBookPicks('', music ? '' : media, music ? '' : genre, pick, !music);
  const q = music ? m : b;
  const data = q.data as (MusicPicks & BookPicks) | undefined;
  const choose = (g: string) => {
    setGenre(g);
    setPick(0);
  };
  if (q.isLoading) return <p className="search-note">Finding picks…</p>;
  if (q.isError || !data) return <p className="empty" role="alert">Couldn’t load picks. Check the connection and try again.</p>;
  const rows = data.rows ?? [];
  const genres = data.genres ?? [];
  const heroItem = data.pick?.item;
  const tile = (it: AlbumCard | BookCard) => (music ? <AlbumTile key={it.id} album={it as AlbumCard} /> : <BookTile key={it.id} book={it as BookCard} />);
  // newer servers send rows of things to request, with pictures, to place among the rows
  const wanted = data.requestRows;
  const suggestedArtists = data.suggestedArtists ?? [];
  const suggestedBooks = data.suggestedBooks ?? [];
  const surprise = () => {
    if (genres.length) choose(genres[Math.floor(Math.random() * genres.length)].id);
    setPick(Math.floor(Math.random() * 12));
  };
  return (
    <div className="picks">
      {(genres.length > 0) && (
        <div className="disc-chips" role="group" aria-label="Narrow by genre">
          <button type="button" className={`chip focusable ${genre === '' ? 'is-on' : ''}`} aria-pressed={genre === ''} onClick={() => choose('')}>For you</button>
          {genres.map((g) => (
            <button key={g.id} type="button" className={`chip focusable ${genre === g.id ? 'is-on' : ''}`} aria-pressed={genre === g.id} onClick={() => choose(g.id)}>{g.name}</button>
          ))}
          <button type="button" className="chip focusable" onClick={surprise}>Surprise me</button>
        </div>
      )}
      {data.empty && (
        <div className="pick-empty glass-thin" role="status">
          <strong>{data.empty.title}</strong>
          <p>{data.empty.message}</p>
        </div>
      )}
      {heroItem && (
        <article className="pick-hero glass-thin" aria-label="Tonight’s pick">
          <div className="pick-hero-art">{tile(heroItem)}</div>
          <div className="pick-hero-text">
            <span className="disc-pick-label">Tonight’s pick</span>
            <h2>{heroItem.title}</h2>
            <span className="why"><i aria-hidden="true" />{data.pick?.reason}</span>
            <button type="button" className="btn focusable" onClick={() => setPick((p) => p + 1)}>Something else</button>
          </div>
        </article>
      )}
      {wanted && wanted.filter((w) => w.after === 0).map((w) => <WantedRowView key={w.id} row={w} media={media} />)}
      {rows.map((r, i) => (
        <div key={r.id} className="picks-group">
          <Row title={r.title} id={r.id} className="row-poster">
            {(r.items as (AlbumCard | BookCard)[]).map(tile)}
          </Row>
          {wanted && wanted.filter((w) => w.after === i + 1 || (i === rows.length - 1 && w.after > rows.length)).map((w) => <WantedRowView key={w.id} row={w} media={media} />)}
        </div>
      ))}
      {!wanted && suggestedArtists.length > 0 && (
        <section className="pick-suggests" aria-labelledby="pick-artists">
          <h2 className="section-title" id="pick-artists">{data.suggestedTitle ?? 'Artists you might like'}</h2>
          <div className="pick-suggest-list">{suggestedArtists.map((s) => <SuggestedArtist key={s.mbid} {...s} />)}</div>
        </section>
      )}
      {!wanted && suggestedBooks.length > 0 && (
        <section className="pick-suggests" aria-labelledby="pick-books">
          <h2 className="section-title" id="pick-books">{data.suggestedTitle ?? 'More by authors you read'}</h2>
          <div className="pick-suggest-list">{suggestedBooks.map((s) => <SuggestedBook key={s.work} {...s} kind={media === 'music' ? undefined : media} />)}</div>
        </section>
      )}
    </div>
  );
}
