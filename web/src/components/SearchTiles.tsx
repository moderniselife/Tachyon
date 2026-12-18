import { Link } from 'react-router-dom';
import { ApiError } from '../api/client';
import { musicAlbumHref, musicArtistHref, useRequestBook, type BookHit, type BookKind, type MusicAlbum, type MusicArtist, type RequestHit } from '../api/requests';
import { tmdbHref } from '../api/tmdb';
import { requestPill } from '../lib/searchMix';
import { Art } from './Art';
import { PosterPill } from './PosterPill';

const art = (poster: string | null | undefined) => ({ poster: poster ?? null, backdrop: null, thumb: null, bg: '#1a1c26', ink: '#f2f3f5' });

/** A title the library doesn't have, in the search grid beside the library's own posters. Opens its request page. */
export function RequestPosterCard({ h }: { h: RequestHit }) {
  const pill = requestPill(h.status);
  const meta = [h.year, h.mediaType === 'tv' ? 'Series' : 'Film'].filter(Boolean).join(' · ');
  return (
    <Link to={tmdbHref(h.mediaType, h.tmdbId)} className="card card-poster has-caption" aria-label={`${h.title}${h.year ? `, ${h.year}` : ''}, ${pill === 'requested' ? 'requested' : 'not in the library, request it'}`}>
      <Art art={art(h.poster)} variant="poster" title={h.title} className="card-art" titleClassName="card-art-title" width={360}>
        <PosterPill pill={pill} />
      </Art>
      <span className="card-name">{h.title}</span>
      <span className="card-sub">{meta}</span>
    </Link>
  );
}

export function RequestAlbumTile({ a }: { a: MusicAlbum }) {
  const pill = requestPill(a.requested);
  return (
    <Link to={musicAlbumHref(a.mbid)} className="card card-poster card-square has-caption" aria-label={`${a.title}, ${a.artist}, ${pill === 'requested' ? 'requested' : 'not in the library, request it'}`}>
      <Art art={art(a.cover)} variant="poster" title={a.title} className="card-art" titleClassName="card-art-title" width={360}>
        <PosterPill pill={pill} />
      </Art>
      <span className="card-name">{a.title}</span>
      <span className="card-sub">{[a.artist, a.year].filter(Boolean).join(' · ')}</span>
    </Link>
  );
}

export function RequestArtistTile({ a }: { a: MusicArtist }) {
  const pill = requestPill(a.requested);
  return (
    <Link to={musicArtistHref(a.mbid)} className="card card-poster card-square card-artist has-caption" aria-label={`${a.name}, ${pill === 'requested' ? 'requested' : 'not in the library, request it'}`}>
      <Art art={art(null)} variant="poster" title={a.name} className="card-art" titleClassName="card-art-title">
        <PosterPill pill={pill} />
      </Art>
      <span className="card-name">{a.name}</span>
      <span className="card-sub">{['Artist', a.disambiguation, a.country].filter(Boolean).join(' · ')}</span>
    </Link>
  );
}

/** A book the library doesn't have: pressing it asks for it, right there in the grid. */
export function RequestBookTile({ b, kind }: { b: BookHit; kind: BookKind }) {
  const req = useRequestBook();
  const asked = req.data?.status ?? b.requested;
  const pill = asked ? 'requested' : 'request';
  const error = req.error instanceof ApiError ? req.error.message : 'Request failed.';
  return (
    <button
      type="button"
      className="card card-poster card-book has-caption focusable"
      disabled={req.isPending || !!asked}
      aria-label={`${b.title}${b.author ? `, ${b.author}` : ''}, ${asked ? 'requested' : 'not in the library, request it'}`}
      onClick={() => req.mutate({ kind, work: b.work })}
    >
      <Art art={art(b.cover)} variant="poster" title={b.title} className="card-art" titleClassName="card-art-title">
        <PosterPill pill={pill} />
      </Art>
      <span className="card-name">{b.title}</span>
      <span className="card-sub" role={req.isError ? 'alert' : undefined}>{req.isError ? error : (b.author ?? '')}</span>
    </button>
  );
}
