import type { MusicSearch } from '../../api/types';
import { IconPlay } from '../../components/Icons';
import { fmtClock } from '../../lib/format';
import { useMusicPlayer } from '../../lib/musicPlayer';
import { AlbumTile, ArtistTile } from './MediaCards';

/** Artists, albums and tracks matching a music search. `heading` prefixes each section title. */
export function MusicResults({ data, heading = '' }: { data: MusicSearch; heading?: string }) {
  const player = useMusicPlayer();
  return (
    <>
      {!!data.artists.length && (<><h2 className="section-title">{heading}Artists</h2><div className="grid grid-square">{data.artists.map((a) => <ArtistTile key={a.id} artist={a} />)}</div></>)}
      {!!data.albums.length && (<><h2 className="section-title">{heading}Albums</h2><div className="grid grid-square">{data.albums.map((a) => <AlbumTile key={a.id} album={a} />)}</div></>)}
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
