import { Link, useParams } from 'react-router-dom';
import type { ApiError } from '../api/client';
import { fmtSubscribers, useYouTubeChannel } from '../api/youtube';
import { YtGrid, YtGridSkeleton } from '../components/YouTube';
import { usePageTitle } from '../lib/usePageTitle';

/** A YouTube channel: its banner, name and newest videos. */
export default function YouTubeChannel() {
  const { id = '' } = useParams();
  const q = useYouTubeChannel(id);
  const c = q.data?.channel;
  usePageTitle(c ? `${c.name} · YouTube` : 'YouTube');
  return (
    <div className="youtube yt-channel">
      <Link to="/youtube" className="lt-muted yt-crumb focusable">YouTube</Link>
      {c?.banner && <div className="yt-banner"><img src={c.banner} alt="" referrerPolicy="no-referrer" /></div>}
      <header className="yt-chan-head">
        {c?.avatar && <img className="yt-avatar" src={c.avatar} alt="" referrerPolicy="no-referrer" />}
        <div>
          <h1>{c?.name ?? q.data?.title ?? ' '}</h1>
          {c?.subscribers != null && <p className="lt-muted">{fmtSubscribers(c.subscribers)}</p>}
        </div>
      </header>
      {q.isLoading && <YtGridSkeleton />}
      {q.error && <p className="empty" role="alert">{(q.error as ApiError).message}</p>}
      {q.data && <YtGrid items={q.data.items} empty="This channel has no videos." />}
    </div>
  );
}
