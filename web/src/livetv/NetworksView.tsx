import { Link } from 'react-router-dom';
import type { Channel, LiveStatus, NetworkSummary } from '../api/livetv';
import { groupByNetwork, pickFeatured, starredFirst } from '../lib/liveNetworks';
import { useFavouriteNetworks } from '../lib/useFavouriteNetworks';
import { useNow } from '../lib/useNow';
import { LiveCard, NetworkMark, NetworkSquare, NetworkTile, OnNowBillboard } from './Networks';

/** Live TV › Networks: what is on now as a billboard, the networks as tiles, then a shelf of live
 *  channel cards per network. Progress and "on now" refresh every 30 seconds. */
export function NetworksView({ channels, networks, status }: { channels: Channel[]; networks: NetworkSummary[] | undefined; status: LiveStatus | undefined }) {
  const now = useNow();
  const [starred] = useFavouriteNetworks();
  const groups = starredFirst(groupByNetwork(channels, networks ?? []), starred);
  const featured = pickFeatured(channels, now, starred);
  return (
    <div className="ltv-networks">
      {featured && <OnNowBillboard featured={featured} now={now} canRecord={status?.canRecord ?? true} />}
      <section className="ltv-sec" aria-labelledby="nw-h">
        <h2 id="nw-h" className="row-title">Networks</h2>
        <div className="nw-tiles">{groups.map((g) => <NetworkTile key={g.network.id} network={g.network} />)}</div>
        <div className="nw-squares">{groups.map((g) => <NetworkSquare key={g.network.id} network={g.network} />)}</div>
      </section>
      {groups.map((g) => (
        <section key={g.network.id} className="ltv-sec" aria-labelledby={`nw-${g.network.id}`}>
          <div className="nw-shelf-head">
            <NetworkMark network={g.network} className="nw-shelf-logo" />
            <h2 id={`nw-${g.network.id}`} className="row-title">{g.network.name}</h2>
            <Link to={`/live/network/${encodeURIComponent(g.network.id)}`} className="nw-all focusable">See all {g.channels.length}<span className="nw-all-long"> {g.channels.length === 1 ? 'channel' : 'channels'}</span></Link>
          </div>
          <div className="lt-shelf">
            {g.channels.map((c) => <div key={c.id} className="lt-cell"><LiveCard channel={c} now={now} /></div>)}
          </div>
        </section>
      ))}
    </div>
  );
}
