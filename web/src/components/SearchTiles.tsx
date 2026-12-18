import { Link, useNavigate } from 'react-router-dom';
import { ApiError } from '../api/client';
import { musicAlbumHref, musicArtistHref, useCreateRequest, useRequestBook, useRequestMusic, useRequestsStatus, type BookHit, type BookKind, type MusicAlbum, type MusicArtist, type RequestHit } from '../api/requests';
import { tmdbHref } from '../api/tmdb';
import { requestPill, type Pill } from '../lib/searchMix';
import { requestsInOneTap } from '../lib/searchActions';
import { Art } from './Art';
import { PosterPill } from './PosterPill';

const art = (poster: string | null | undefined) => ({ poster: poster ?? null, backdrop: null, thumb: null, bg: '#1a1c26', ink: '#f2f3f5' });

/** A title the library doesn't have, in the search grid beside the library's own posters. Opens its request page. */
const errorText = (e: unknown) => (e instanceof ApiError ? e.message : 'The request did not go through. Try again.');

/** The chip of a title that can be requested: asks right away when it can, else opens the request page. Nothing for a profile that can't request. */
function RequestChip({ pill, name, busy, onPress }: { pill: Pill; name: string; busy: boolean; onPress: () => void }) {
  const { data: status } = useRequestsStatus();
  if (pill === 'request' && status?.canRequest === false) return null;
  return <PosterPill pill={pill} busy={busy} label={`Request ${name}`} onPress={onPress} />;
}

/** A title the library doesn't have, in the search grid beside the library's own posters. Opens its request page; the chip asks for a film in one tap and opens the page for a show (to pick seasons). */
export function RequestPosterCard({ h }: { h: RequestHit }) {
  const navigate = useNavigate();
  const create = useCreateRequest();
  const pill = create.isSuccess ? 'requested' : requestPill(h.status);
  const meta = [h.year, h.mediaType === 'tv' ? 'Series' : 'Film'].filter(Boolean).join(' · ');
  const href = tmdbHref(h.mediaType, h.tmdbId);
  return (
    <Link to={href} className="card card-poster has-caption" aria-label={`${h.title}${h.year ? `, ${h.year}` : ''}, ${pill === 'requested' ? 'requested' : 'not in the library, request it'}`}>
      <Art art={art(h.poster)} variant="poster" title={h.title} className="card-art" titleClassName="card-art-title" width={360}>
        <RequestChip pill={pill} name={h.title} busy={create.isPending} onPress={() => (requestsInOneTap(h.mediaType) ? create.mutate({ mediaType: h.mediaType, tmdbId: h.tmdbId }) : navigate(href))} />
      </Art>
      <span className="card-name">{h.title}</span>
      <span className="card-sub" role={create.isError ? 'alert' : undefined}>{create.isError ? errorText(create.error) : meta}</span>
    </Link>
  );
}

/** An album that can be requested: the chip asks for it in one tap. */
export function RequestAlbumTile({ a }: { a: MusicAlbum }) {
  const create = useRequestMusic();
  const pill = create.isSuccess ? 'requested' : requestPill(a.requested);
  return (
    <Link to={musicAlbumHref(a.mbid)} className="card card-poster card-square has-caption" aria-label={`${a.title}, ${a.artist}, ${pill === 'requested' ? 'requested' : 'not in the library, request it'}`}>
      <Art art={art(a.cover)} variant="poster" title={a.title} className="card-art" titleClassName="card-art-title" width={360}>
        <RequestChip pill={pill} name={a.title} busy={create.isPending} onPress={() => create.mutate({ kind: 'album', mbid: a.mbid })} />
      </Art>
      <span className="card-name">{a.title}</span>
      <span className="card-sub" role={create.isError ? 'alert' : undefined}>{create.isError ? errorText(create.error) : [a.artist, a.year].filter(Boolean).join(' · ')}</span>
    </Link>
  );
}

/** An artist: asking means choosing which albums, so the chip opens the artist's request page. */
export function RequestArtistTile({ a }: { a: MusicArtist }) {
  const navigate = useNavigate();
  const pill = requestPill(a.requested);
  return (
    <Link to={musicArtistHref(a.mbid)} className="card card-poster card-square card-artist has-caption" aria-label={`${a.name}, ${pill === 'requested' ? 'requested' : 'not in the library, request it'}`}>
      <Art art={art(null)} variant="poster" title={a.name} className="card-art" titleClassName="card-art-title">
        <RequestChip pill={pill} name={a.name} busy={false} onPress={() => navigate(musicArtistHref(a.mbid))} />
      </Art>
      <span className="card-name">{a.name}</span>
      <span className="card-sub">{['Artist', a.disambiguation, a.country].filter(Boolean).join(' · ')}</span>
    </Link>
  );
}

/** A book the library doesn't have: pressing the poster or its chip asks for it, right there in the grid (a book has no page to choose on). */
export function RequestBookTile({ b, kind }: { b: BookHit; kind: BookKind }) {
  const req = useRequestBook();
  const asked = req.data?.status ?? b.requested;
  const pill = asked ? 'requested' : 'request';
  const ask = () => { if (!asked && !req.isPending) req.mutate({ kind, work: b.work }); };
  return (
    <div className="card card-poster card-book has-caption" aria-label={`${b.title}${b.author ? `, ${b.author}` : ''}, ${asked ? 'requested' : 'not in the library, request it'}`} onClick={ask}>
      <Art art={art(b.cover)} variant="poster" title={b.title} className="card-art" titleClassName="card-art-title">
        <RequestChip pill={pill} name={b.title} busy={req.isPending} onPress={ask} />
      </Art>
      <span className="card-name">{b.title}</span>
      <span className="card-sub" role={req.isError ? 'alert' : undefined}>{req.isError ? errorText(req.error) : (b.author ?? '')}</span>
    </div>
  );
}
