import { Link, useNavigate } from 'react-router-dom';
import { channelSource, useChannelSearch, useLiveStatus } from '../api/livetv';
import { progressAt } from '../lib/guide';
import { ChannelLogo } from './ChannelLogo';

/** Live TV channels matching a search, under the title results on the search page. */
export function LiveSearchResults({ q }: { q: string }) {
  const { data: status } = useLiveStatus();
  const on = !!status?.enabled && !!status?.canPlay;
  const { data } = useChannelSearch(q, on);
  const navigate = useNavigate();
  if (!on || !data || data.items.length === 0) return null;
  const now = Date.now();
  return (
    <section className="search-live" aria-labelledby="search-live-h">
      <div className="search-live-head">
        <h2 id="search-live-h">Live TV</h2>
        {data.total > data.items.length && (
          <Link className="focusable" to={`/live?q=${encodeURIComponent(q.trim())}`}>
            All {data.total.toLocaleString()} channels
          </Link>
        )}
      </div>
      <ul className="tv-list">
        {data.items.map((c) => (
          <li key={c.id} className="tv-item">
            <button type="button" className="tv-chan focusable" onClick={() => navigate(`/live/${c.id}`)}>
              <span className="tv-num">{c.number}</span>
              <span className="tv-logo"><ChannelLogo channel={c} fallback={c.name.slice(0, 2)} /></span>
              <span className="tv-text">
                <span className="tv-name">{c.name}{c.hd && <i className="tv-hd">HD</i>}{c.region && <i className="tv-region">{c.region}</i>}<i className="tv-region tv-source">{channelSource(c)}</i></span>
                <span className="tv-now">{c.now ? c.now.title : c.network?.name ?? c.tunerName}</span>
                {c.now && <span className="tv-bar" aria-hidden="true"><i style={{ width: `${progressAt(c.now, now) * 100}%` }} /></span>}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
