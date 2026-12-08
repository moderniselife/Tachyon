import { useNavigate, useParams } from 'react-router-dom';
import { useArtist } from '../../api/media';
import { IconBack, IconPlay, IconShuffle } from '../../components/Icons';
import { useMusicPlayer } from '../../lib/musicPlayer';
import { usePageTitle } from '../../lib/usePageTitle';
import { AlbumTile } from './MediaCards';

export default function ArtistPage() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const { data: artist, isError, refetch } = useArtist(id);
  const player = useMusicPlayer();
  usePageTitle(artist?.name);
  if (isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn't load this artist.</p>
        <button type="button" className="btn focusable" onClick={() => void refetch()}>Try again</button>
      </div>
    );
  }
  return (
    <div className="library">
      <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={18} />Back</button>
      <header className="lib-head">
        <div className="lib-title">
          {artist ? <h1>{artist.name}</h1> : <div className="skel lib-title-sk" />}
          {artist && <span>{artist.meta}</span>}
        </div>
        {artist && (
          <div className="tp-actions">
            <button type="button" className="btn btn-primary focusable" onClick={() => void player.play({ artistId: artist.id })}><IconPlay size={16} />Play all</button>
            <button type="button" className="btn focusable" onClick={() => void player.play({ artistId: artist.id, shuffle: true })}><IconShuffle size={16} />Shuffle</button>
          </div>
        )}
      </header>
      <div className="grid grid-square">{artist?.albums.map((a) => <AlbumTile key={a.id} album={a} showArtist={false} />)}</div>
    </div>
  );
}
