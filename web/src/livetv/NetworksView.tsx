import { Link } from 'react-router-dom';
import type { LiveStatus, NetworkSummary } from '../api/livetv';
import { pickFeatured, starredFirst } from '../lib/liveNetworks';
import { useFavouriteNetworks } from '../lib/useFavouriteNetworks';
import { useNow } from '../lib/useNow';
import { LiveCard, NetworkMark, NetworkSquare, NetworkTile, OnNowBillboard } from './Networks';

/** Live TV › Networks: what is on now as a billboard, the networks as tiles, then a shelf per
 *  network of a dozen of its channels (on now with a picture first); "See all" opens the network,
 *  a page at a time. Nothing here loads every channel: a server with 20,000 drew them all. */
export function NetworksView({ networks, status }: { networks: NetworkSummary[]; status: LiveStatus | undefined }) {
  const now = useNow();
  const [starred] = useFavouriteNetworks();
  const groups = starredFirst(
    networks.map((network) => ({ network, channels: network.preview ?? [] })),
    starred,
  );
  const featured = pickFeatured(
    groups.flatMap((g) => g.channels),
    now,
    starred,
  );
  return (
    <div className="ltv-networks">
      {featured && <OnNowBillboard featured={featured} now={now} canRecord={status?.canRecord ?? true} />}
      <section className="ltv-sec" aria-labelledby="nw-h">
        <h2 id="nw-h" className="row-title">Networks</h2>
        <div className="nw-tiles">{groups.map((g) => <NetworkTile key={g.network.id} network={g.network} />)}</div>
        <div className="nw-squares">{groups.map((g) => <NetworkSquare key={g.network.id} network={g.network} />)}</div>
      </section>
      {groups
        .filter((g) => g.channels.length > 0)
        .map((g) => (
          <section key={g.network.id} className="ltv-sec" aria-labelledby={`nw-${g.network.id}`}>
            <div className="nw-shelf-head">
              <NetworkMark network={g.network} className="nw-shelf-logo" />
              <h2 id={`nw-${g.network.id}`} className="row-title">{g.network.name}</h2>
              <Link to={`/live/network/${encodeURIComponent(g.network.id)}`} className="nw-all focusable">
                See all {g.network.channelCount.toLocaleString()}
                <span className="nw-all-long"> {g.network.channelCount === 1 ? 'channel' : 'channels'}</span>
              </Link>
            </div>
            <div className="lt-shelf">
              {g.channels.map((c) => <div key={c.id} className="lt-cell"><LiveCard channel={c} now={now} /></div>)}
            </div>
          </section>
        ))}
    </div>
  );
}
