import '../../styles/musicrequest.css';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { ApiError } from '../../api/client';
import {
  musicAlbumHref,
  musicStatusLabel,
  useMusicAlbumPage,
  useMusicArtistPage,
  useRequestMusic,
  type MusicAlbum,
  type MusicSong,
} from '../../api/requests';
import { IconBack } from '../../components/Icons';
import { Row } from '../../components/Cards';
import { usePageTitle } from '../../lib/usePageTitle';

// An artist's or album's page for music the server doesn't have (Discover and Search open these):
// their most played songs, albums and singles, and a Request for each album or single song.

function errorText(e: unknown, fallback: string) {
  return e instanceof ApiError ? e.message : fallback;
}

const duration = (s?: number | null) => (s ? `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}` : '');

/** In the library, already asked for (its status), or a Request button. */
function RequestState({ inLibrary, requested, label, what, onRequest, busy, primary = false }: {
  inLibrary: boolean; requested?: string | null; label: string; what: string; onRequest: () => void; busy: boolean; primary?: boolean;
}) {
  if (inLibrary) return <span className="chip is-static mr-state is-here">In your library</span>;
  if (requested) return <span className="chip is-static mr-state">{musicStatusLabel[requested] ?? 'Requested'}</span>;
  return (
    <button type="button" className={`btn ${primary ? 'btn-primary' : 'btn-sm'} focusable`} disabled={busy} onClick={onRequest} aria-label={`${label}: ${what}`}>
      {busy ? 'Requesting…' : label}
    </button>
  );
}

function SongRow({ song, n, showAlbum }: { song: MusicSong; n: number; showAlbum: boolean }) {
  const req = useRequestMusic();
  return (
    <li className="mr-song">
      <span className="mr-song-n" aria-hidden="true">{n}</span>
      {showAlbum && (
        <span className="mr-song-cover" aria-hidden="true">{song.cover ? <img src={song.cover} alt="" loading="lazy" /> : null}</span>
      )}
      <span className="mr-song-text">
        <span className="mr-song-title">{song.title}</span>
        <span className="mr-song-meta">{[showAlbum ? song.album : null, duration(song.seconds)].filter(Boolean).join(' · ')}</span>
        {req.isError && <span className="req-error" role="alert">{errorText(req.error, 'Request failed.')}</span>}
      </span>
      <RequestState
        inLibrary={song.inLibrary}
        requested={req.data?.status ?? song.requested}
        label="Request"
        what={song.title}
        busy={req.isPending}
        onRequest={() => req.mutate({ kind: 'track', mbid: song.id })}
      />
    </li>
  );
}

function AlbumCard({ a }: { a: MusicAlbum }) {
  const status = a.inLibrary ? 'In your library' : a.requested ? (musicStatusLabel[a.requested] ?? 'Requested') : null;
  return (
    <Link to={musicAlbumHref(a.mbid)} className="card card-square has-caption mr-album focusable">
      <span className="card-art mr-album-art">
        <img src={a.cover} alt="" loading="lazy" onError={(e) => { (e.target as HTMLImageElement).style.visibility = 'hidden'; }} />
        {status && <span className="card-tag">{status}</span>}
      </span>
      <span className="card-name">{a.title}</span>
      <span className="card-sub">{[a.year, a.type === 'Album' ? null : a.type].filter(Boolean).join(' · ')}</span>
    </Link>
  );
}

function AlbumRow({ title, id, albums }: { title: string; id: string; albums: MusicAlbum[] }) {
  if (albums.length === 0) return null;
  return (
    <Row title={title} id={id} className="row-square">
      {albums.map((a) => <AlbumCard key={a.mbid} a={a} />)}
    </Row>
  );
}

function Failed({ message, retry }: { message: string; retry: () => void }) {
  return (
    <div className="page-error" role="alert">
      <p>{message}</p>
      <button type="button" className="btn focusable" onClick={retry}>Try again</button>
    </div>
  );
}

export function MusicArtistToRequest() {
  const { mbid = '' } = useParams();
  const navigate = useNavigate();
  const page = useMusicArtistPage(mbid);
  const req = useRequestMusic();
  const p = page.data;
  usePageTitle(p?.artist.name);
  if (page.isError) return <Failed message={errorText(page.error, "Couldn't load this artist.")} retry={() => void page.refetch()} />;
  const requested = req.data?.status ?? p?.requested;
  return (
    <div className="mr-page">
      <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={18} />Back</button>
      <header className="mr-head">
        <span className="mr-head-image round" aria-hidden="true">{p?.artist.image ? <img src={p.artist.image} alt="" /> : null}</span>
        <div className="mr-head-text">
          {p ? <h1>{p.artist.name}</h1> : <div className="skel lib-title-sk" />}
          {p && <span className="mr-head-meta">{['Artist', p.artist.disambiguation, p.artist.country].filter(Boolean).join(' · ')}</span>}
          {p && (
            <div className="mr-head-actions">
              {requested ? (
                <span className="chip is-static mr-state">{req.data?.albums !== undefined ? `Requested ${req.data.albums} albums` : musicStatusLabel[requested] ?? 'Requested'}</span>
              ) : (
                <button type="button" className="btn btn-primary focusable" disabled={req.isPending} onClick={() => req.mutate({ kind: 'artist', mbid, watch: true })}>
                  {req.isPending ? 'Requesting…' : 'Request every album'}
                </button>
              )}
              {!requested && <span className="mr-head-note">And new ones as they come out</span>}
            </div>
          )}
          {req.isError && <span className="req-error" role="alert">{errorText(req.error, 'Request failed.')}</span>}
        </div>
      </header>
      {page.isLoading && <p className="search-note" role="status">Looking them up…</p>}
      {p && p.songs.length > 0 && (
        <section className="mr-section" aria-labelledby="mr-songs">
          <h2 id="mr-songs" className="row-title">Popular songs</h2>
          <ol className="mr-songs">{p.songs.map((s, i) => <SongRow key={s.id} song={s} n={i + 1} showAlbum />)}</ol>
        </section>
      )}
      {p && (
        <>
          <AlbumRow title="Albums" id="mr-albums" albums={p.albums} />
          <AlbumRow title="Singles and EPs" id="mr-singles" albums={p.singles} />
          <AlbumRow title="Live, compilations and soundtracks" id="mr-other" albums={p.otherAlbums} />
          {p.albums.length + p.singles.length + p.otherAlbums.length + p.songs.length === 0 && <p className="empty">MusicBrainz lists nothing by them yet.</p>}
        </>
      )}
    </div>
  );
}

export function MusicAlbumToRequest() {
  const { mbid = '' } = useParams();
  const navigate = useNavigate();
  const page = useMusicAlbumPage(mbid);
  const req = useRequestMusic();
  const p = page.data;
  usePageTitle(p?.album.title);
  if (page.isError) return <Failed message={errorText(page.error, "Couldn't load this album.")} retry={() => void page.refetch()} />;
  return (
    <div className="mr-page">
      <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={18} />Back</button>
      <header className="mr-head">
        <span className="mr-head-image" aria-hidden="true">{p ? <img src={p.album.cover} alt="" onError={(e) => { (e.target as HTMLImageElement).style.visibility = 'hidden'; }} /> : null}</span>
        <div className="mr-head-text">
          {p ? <h1>{p.album.title}</h1> : <div className="skel lib-title-sk" />}
          {p && <span className="mr-head-meta">{[p.album.artist, p.album.year, p.album.type, p.songs.length ? `${p.songs.length} songs` : null].filter(Boolean).join(' · ')}</span>}
          {p && (
            <div className="mr-head-actions">
              <RequestState
                inLibrary={p.album.inLibrary}
                requested={req.data?.status ?? p.album.requested}
                label="Request album"
                what={p.album.title}
                busy={req.isPending}
                primary
                onRequest={() => req.mutate({ kind: 'album', mbid })}
              />
            </div>
          )}
          {req.isError && <span className="req-error" role="alert">{errorText(req.error, 'Request failed.')}</span>}
        </div>
      </header>
      {page.isLoading && <p className="search-note" role="status">Looking it up…</p>}
      {p && p.songs.length > 0 && (
        <section className="mr-section" aria-labelledby="mr-tracks">
          <h2 id="mr-tracks" className="row-title">Songs</h2>
          <ol className="mr-songs">{p.songs.map((s, i) => <SongRow key={`${s.id}-${i}`} song={s} n={s.position ?? i + 1} showAlbum={false} />)}</ol>
        </section>
      )}
    </div>
  );
}
