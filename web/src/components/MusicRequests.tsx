import '../styles/musicrequest.css';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { ApiError } from '../api/client';
import { RequestProgress } from './RequestProgress';
import {
  musicAlbumHref,
  musicArtistHref,
  musicStatusLabel,
  useArtistAlbums,
  useMusicRequestAction,
  useMusicRequests,
  useMusicSearch,
  useRequestMusic,
  type MusicAlbum,
  type MusicArtist,
  type MusicRequest,
} from '../api/requests';

function errorText(e: unknown, fallback: string) {
  return e instanceof ApiError ? e.message : fallback;
}

function AlbumRow({ a }: { a: MusicAlbum }) {
  const req = useRequestMusic();
  const asked = req.data?.status ?? a.requested;
  return (
    <li className="req-hit req-album">
      <span className="req-poster req-cover" aria-hidden="true">
        <img src={a.cover} alt="" loading="lazy" onError={(e) => { (e.target as HTMLImageElement).style.visibility = 'hidden'; }} />
      </span>
      <div className="req-text">
        <Link to={musicAlbumHref(a.mbid)} className="req-open focusable"><strong>{a.title}</strong></Link>
        <span className="req-meta">{[a.artist, a.year, a.type === 'EP' ? 'EP' : a.studio ? 'Album' : a.type].filter(Boolean).join(' · ')}</span>
        <div className="req-actions">
          {a.inLibrary ? (
            <span className="chip is-static">In your library</span>
          ) : asked ? (
            <span className="chip is-static">{musicStatusLabel[asked] ?? 'Requested'}</span>
          ) : (
            <button type="button" className="btn btn-primary focusable" disabled={req.isPending} onClick={() => req.mutate({ kind: 'album', mbid: a.mbid })}>
              {req.isPending ? 'Requesting…' : 'Request album'}
            </button>
          )}
          {req.isError && <span className="req-error" role="alert">{errorText(req.error, 'Request failed.')}</span>}
        </div>
      </div>
    </li>
  );
}

function ArtistRow({ a }: { a: MusicArtist }) {
  const [open, setOpen] = useState(false);
  const [watch, setWatch] = useState(true);
  const req = useRequestMusic();
  const albums = useArtistAlbums(open ? a.mbid : null);
  const asked = req.data?.status ?? a.requested;
  return (
    <li className="req-hit req-artist">
      <div className="req-text">
        <Link to={musicArtistHref(a.mbid)} className="req-open focusable"><strong>{a.name}</strong></Link>
        <span className="req-meta">{['Artist', a.disambiguation, a.country].filter(Boolean).join(' · ')}</span>
        <div className="req-actions">
          {asked ? (
            <span className="chip is-static">{req.data?.albums !== undefined ? `Requested ${req.data.albums} albums` : musicStatusLabel[asked] ?? 'Requested'}</span>
          ) : (
            <>
              <button type="button" className="btn btn-primary focusable" disabled={req.isPending} onClick={() => req.mutate({ kind: 'artist', mbid: a.mbid, watch })}>
                {req.isPending ? 'Requesting…' : 'Request every studio album'}
              </button>
              <label className="req-check">
                <input type="checkbox" checked={watch} onChange={(e) => setWatch(e.target.checked)} /> And new albums as they come out
              </label>
            </>
          )}
          <button type="button" className="btn focusable" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? 'Hide albums' : 'Show albums'}
          </button>
          {req.isError && <span className="req-error" role="alert">{errorText(req.error, 'Request failed.')}</span>}
        </div>
        {open && albums.isLoading && <p className="search-note">Looking up albums…</p>}
        {open && albums.isError && <p className="search-note" role="alert">{errorText(albums.error, "Couldn't load the albums.")}</p>}
        {open && albums.data && albums.data.albums.length === 0 && <p className="search-note">No studio albums listed.</p>}
        {open && albums.data && albums.data.albums.length > 0 && (
          <ul className="req-list req-sublist">{albums.data.albums.map((al) => <AlbumRow key={al.mbid} a={al} />)}</ul>
        )}
      </div>
    </li>
  );
}

function RequestLine({ r, manage }: { r: MusicRequest; manage: boolean }) {
  const act = useMusicRequestAction();
  return (
    <li>
      <span className="req-poster req-poster-sm req-cover" aria-hidden="true">
        {r.cover ? <img src={r.cover} alt="" loading="lazy" onError={(e) => { (e.target as HTMLImageElement).style.visibility = 'hidden'; }} /> : null}
      </span>
      <span className="req-text">
        <strong>{r.title}</strong>
        <span className="req-meta">
          {[r.kind === 'artist' ? (r.watch ? 'Artist, and new albums' : 'Artist, every studio album') : r.artist, r.year, manage ? r.userName : null, new Date(r.createdAt).toLocaleDateString()].filter(Boolean).join(' · ')}
        </span>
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

/** Music on the Requests page: search MusicBrainz, request albums or artists, see requests. */
/** Search with the Music chip on: artists and albums the server doesn't have, to request. */
export function MusicToRequest({ q }: { q: string }) {
  const results = useMusicSearch(q, q.trim().length > 1);
  const artists = results.data?.artists ?? [];
  const albums = results.data?.albums ?? [];
  if (results.isError) return <p className="search-note" role="alert">{errorText(results.error, 'Couldn’t search for music to request.')}</p>;
  if (artists.length + albums.length === 0) return results.isFetching ? <p className="search-note" role="status">Looking for music to request…</p> : null;
  return (
    <section className="search-missing" aria-labelledby="music-to-request" aria-busy={results.isFetching}>
      <h2 id="music-to-request" className="search-missing-title">Not on the server</h2>
      {artists.length > 0 && <ul className="req-list">{artists.map((a) => <ArtistRow key={a.mbid} a={a} />)}</ul>}
      {albums.length > 0 && <ul className="req-list">{albums.map((a) => <AlbumRow key={a.mbid} a={a} />)}</ul>}
    </section>
  );
}

export function MusicRequests({ q }: { q: string }) {
  const results = useMusicSearch(q, true);
  const mine = useMusicRequests('mine');
  const manage = !!mine.data?.canManage;
  const all = useMusicRequests(manage ? 'all' : 'mine');
  const waiting = manage ? (all.data?.requests ?? []).filter((r) => r.status === 'pending' && !r.parentId) : [];
  const own = (mine.data?.requests ?? []).filter((r) => !r.parentId || r.kind === 'album');
  return (
    <>
      {results.isError && <p className="empty" role="alert">{errorText(results.error, 'Search failed.')}</p>}
      {q.length > 1 && results.data && results.data.artists.length + results.data.albums.length === 0 && <p className="empty">No matches.</p>}
      {results.data && results.data.artists.length > 0 && (
        <>
          <h2 className="section-title">Artists</h2>
          <ul className="req-list" aria-busy={results.isFetching}>{results.data.artists.map((a) => <ArtistRow key={a.mbid} a={a} />)}</ul>
        </>
      )}
      {results.data && results.data.albums.length > 0 && (
        <>
          <h2 className="section-title">Albums</h2>
          <ul className="req-list" aria-busy={results.isFetching}>{results.data.albums.map((a) => <AlbumRow key={a.mbid} a={a} />)}</ul>
        </>
      )}
      {waiting.length > 0 && (
        <>
          <h2 className="section-title">Music waiting for approval</h2>
          <ul className="req-mine">{waiting.map((r) => <RequestLine key={r.id} r={r} manage />)}</ul>
        </>
      )}
      <h2 className="section-title">Your music requests</h2>
      {mine.data && own.length === 0 && <p className="empty">No music requested yet. FLAC is fetched when there is one, otherwise MP3 at 320 kbps.</p>}
      {own.length > 0 && <ul className="req-mine">{own.map((r) => <RequestLine key={r.id} r={r} manage={manage} />)}</ul>}
    </>
  );
}
