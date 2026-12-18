import type { MusicAlbum as CatalogAlbum, MusicArtist as CatalogArtist } from '../../api/requests';
import type { MusicSearch } from '../../api/types';
import { RequestAlbumTile, RequestArtistTile } from '../../components/SearchTiles';
import { fold, rankByMatch } from '../../lib/searchMix';
import { IconPlay } from '../../components/Icons';
import { fmtClock } from '../../lib/format';
import { useMusicPlayer } from '../../lib/musicPlayer';
import { AlbumTile, ArtistTile } from './MediaCards';

/**
 * Artists and albums the library has, mixed with ones that can only be requested, best match first.
 * Requestable ones the library already shows are dropped.
 */
export function mixMusic(data: MusicSearch, query: string, askArtists: CatalogArtist[] = [], askAlbums: CatalogAlbum[] = []) {
  const haveArtist = new Set(data.artists.map((a) => fold(a.name)));
  const haveAlbum = new Set(data.albums.map((a) => fold(`${a.title} ${a.artist}`)));
  const artists = rankByMatch<{ name: string; node: JSX.Element }>(
    [
      ...data.artists.map((a) => ({ name: a.name, node: <ArtistTile key={`l${a.id}`} artist={a} pill /> })),
      ...askArtists.filter((a) => !haveArtist.has(fold(a.name))).map((a) => ({ name: a.name, node: <RequestArtistTile key={`r${a.mbid}`} a={a} /> })),
    ],
    query,
    (x) => x.name,
  ).map((x) => x.node);
  const albums = rankByMatch<{ name: string; node: JSX.Element }>(
    [
      ...data.albums.map((a) => ({ name: a.title, node: <AlbumTile key={`l${a.id}`} album={a} pill /> })),
      ...askAlbums.filter((a) => !a.inLibrary && !haveAlbum.has(fold(`${a.title} ${a.artist}`))).map((a) => ({ name: a.title, node: <RequestAlbumTile key={`r${a.mbid}`} a={a} /> })),
    ],
    query,
    (x) => x.name,
  ).map((x) => x.node);
  return { artists, albums };
}

/** Artists, albums and tracks matching a music search. `heading` prefixes each section title. */
export function MusicResults({ data, heading = '', query = '', askArtists, askAlbums }: { data: MusicSearch; heading?: string; query?: string; askArtists?: CatalogArtist[]; askAlbums?: CatalogAlbum[] }) {
  const player = useMusicPlayer();
  const mixed = askArtists || askAlbums;
  const { artists, albums } = mixMusic(data, query, askArtists, askAlbums);
  return (
    <>
      {mixed ? (
        <>
          {!!artists.length && (<><h2 className="section-title">{heading}Artists</h2><div className="grid grid-square">{artists}</div></>)}
          {!!albums.length && (<><h2 className="section-title">{heading}Albums</h2><div className="grid grid-square">{albums}</div></>)}
        </>
      ) : (
        <>
          {!!data.artists.length && (<><h2 className="section-title">{heading}Artists</h2><div className="grid grid-square">{data.artists.map((a) => <ArtistTile key={a.id} artist={a} />)}</div></>)}
          {!!data.albums.length && (<><h2 className="section-title">{heading}Albums</h2><div className="grid grid-square">{data.albums.map((a) => <AlbumTile key={a.id} album={a} />)}</div></>)}
        </>
      )}
      {!!data.tracks.length && (
        <>
          <h2 className="section-title">{heading}Tracks</h2>
          <ul className="tracklist">
            {data.tracks.map((t) => (
              <li key={t.id} className="track">
                <button type="button" className="track-num focusable" aria-label={`Play ${t.title}`} onClick={() => void player.play({ trackIds: [t.id] })}><IconPlay size={14} /></button>
                <span className="track-text"><span className="track-title">{t.title}</span><span className="track-artist">{t.artist} · {t.album}</span></span>
                <span className="track-codec">{t.codec}</span>
                <span className="track-time">{t.durationMs ? fmtClock(t.durationMs) : ''}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </>
  );
}

export const musicHits = (d?: MusicSearch) => (d ? d.artists.length + d.albums.length + d.tracks.length : 0);
