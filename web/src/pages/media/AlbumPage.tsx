import { Fragment } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { useAlbum } from '../../api/media';
import { Art } from '../../components/Art';
import { ShareButton } from '../../components/ShareButton';
import { IconBack, IconPlay, IconPlus, IconShuffle } from '../../components/Icons';
import { fmtClock, fmtDuration } from '../../lib/format';
import { useMusicPlayer } from '../../lib/musicPlayer';
import { usePageTitle } from '../../lib/usePageTitle';
import { AddToPlaylist, AddToPlaylistButton } from './MusicPlaylists';

export default function AlbumPage() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const { data: album, isError, refetch } = useAlbum(id);
  const player = useMusicPlayer();
  usePageTitle(album?.title);

  if (isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn't load this album.</p>
        <button type="button" className="btn focusable" onClick={() => void refetch()}>Try again</button>
      </div>
    );
  }
  if (!album) return <div className="album-head"><div className="skel album-cover" /><div className="album-info"><div className="skel" style={{ height: 52, width: '60%' }} /></div></div>;

  const playing = player.current;
  return (
    <div className="album-page">
      <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={18} />Back</button>
      <div className="album-head">
        <Art art={album.art} variant="poster" title={album.title} className="album-cover" titleClassName="tp-poster-title" width={780} />
        <div className="album-info">
          <h1>{album.title}</h1>
          <p className="album-sub">
            <Link to={`/artist/${album.artistId}`} className="focusable">{album.artist}</Link>
            <span> · {[album.year, `${album.trackCount} ${album.trackCount === 1 ? 'track' : 'tracks'}`, fmtDuration(album.durationMs), album.genre].filter(Boolean).join(' · ')}</span>
          </p>
          <div className="tp-actions">
            <button type="button" className="btn btn-primary focusable" onClick={() => void player.play({ albumId: album.id })}><IconPlay size={16} />Play</button>
            <button type="button" className="btn focusable" onClick={() => void player.play({ albumId: album.id, shuffle: true })}><IconShuffle size={16} />Shuffle</button>
            <button type="button" className="btn focusable" onClick={() => void player.addToQueue({ albumId: album.id }, 'last')}><IconPlus size={16} />Add to queue</button>
            <ShareButton kind="album" id={album.id} name={album.title} iconOnly={false} />
            <AddToPlaylistButton trackIds={album.tracks.map((t) => t.id)} />
          </div>
        </div>
      </div>
      <ol className="tracklist" aria-label="Tracks">
        {album.tracks.map((t, i) => {
          const showDisc = album.discs > 1 && (i === 0 || album.tracks[i - 1].disc !== t.disc);
          const isCurrent = playing?.id === t.id;
          return (
            <Fragment key={t.id}>
              {showDisc && <li className="disc-head" aria-hidden="true">Disc {t.disc}</li>}
              <li className={`track ${isCurrent ? 'is-current' : ''}`}>
                <button type="button" className="track-num focusable" aria-label={`Play ${t.title}`} onClick={() => void player.play({ albumId: album.id, startTrackId: t.id })}>
                  <span className="tn-n">{isCurrent && player.playing ? '♪' : t.track ?? i + 1}</span>
                  <IconPlay size={14} className="tn-play" />
                </button>
                <span className="track-text">
                  <span className="track-title">{t.title}</span>
                  {t.artist !== album.artist && <span className="track-artist">{t.artist}</span>}
                </span>
                <span className="track-codec">{[t.codec, t.bitDepth && t.sampleRate ? `${t.bitDepth}/${Math.round(t.sampleRate / 100) / 10}` : null].filter(Boolean).join(' ')}</span>
                <span className="track-time">
                  {t.durationMs ? fmtClock(t.durationMs) : ''}
                  <button type="button" className="mp-btn track-add focusable" aria-label={`Play ${t.title} next`} onClick={() => void player.addToQueue({ trackIds: [t.id] }, 'next')}><IconPlus size={16} /></button>
                  <AddToPlaylist trackIds={[t.id]} label={`Add ${t.title} to a playlist`} />
                </span>
              </li>
            </Fragment>
          );
        })}
      </ol>
    </div>
  );
}
