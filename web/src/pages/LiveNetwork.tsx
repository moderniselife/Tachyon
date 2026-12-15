import { Link, useParams } from 'react-router-dom';
import { channelSource, fmtTime, GEO_BLOCKED, useLiveStatus, useNetworkPages, useNetworks, useSchedule, type Channel } from '../api/livetv';
import { useCallback, useDeferredValue, useMemo, useState } from 'react';
import { useInfiniteSentinel } from './media/useInfiniteSentinel';
import { useAmbient } from '../components/Ambient';
import { IconPlay } from '../components/Icons';
import { Skel } from '../components/Skeleton';
import { HealthDot } from '../livetv/HealthDot';
import { ChannelLogo } from '../livetv/ChannelLogo';
import { NetworkMark } from '../livetv/Networks';
import { airing, tint } from '../lib/liveNetworks';
import { progressAt } from '../lib/guide';
import { useFavouriteNetworks } from '../lib/useFavouriteNetworks';
import { useNow } from '../lib/useNow';
import { usePageTitle } from '../lib/usePageTitle';
import type { CSSProperties } from 'react';

function OnNowRow({ channel, now, canRecord }: { channel: Channel; now: number; canRecord: boolean }) {
  const p = airing(channel, now);
  const schedule = useSchedule();
  const next = channel.next;
  const rec = p?.recordingState && p.recordingState !== 'cancelled' ? p.recordingState : schedule.isSuccess ? 'scheduled' : null;
  const pct = p ? `${Math.round(progressAt(p, now) * 100)}%` : '0%';
  return (
    <div className="nwp-row glass-thin" style={{ '--wash': tint(channel.network?.colour ?? null, 40) } as CSSProperties}>
      <Link to={`/live/${channel.id}`} className="nwp-chan focusable" aria-label={`Watch ${channel.name}`}>
        <span className="lt-logochip nwp-chip"><ChannelLogo channel={channel} fallback={<b>{channel.name}</b>} /></span>
        <span className="lt-muted"><HealthDot health={channel.health} />{channel.number} · {channel.name}{channel.region ? ` · ${channel.region}` : ''}</span>
        <span className="lt-source">{channelSource(channel)}</span>
      </Link>
      <div className="lt-art art nwp-art">
        {p?.icon ? <img className="cover is-loaded" src={p.icon} alt="" loading="lazy" /> : <div className="lt-wash"><ChannelLogo channel={channel} fallback={<b>{channel.name}</b>} /></div>}
        {p && <span className="lt-bar" aria-hidden="true"><i style={{ width: pct }} /></span>}
      </div>
      <div className="nwp-main">
        <div className="nwp-kicker">{p ? <><span className="lt-live">LIVE</span><span className="lt-muted">until {fmtTime(p.stop)}</span></> : <span className="lt-muted">No guide data</span>}</div>
        {p && <div className="nwp-title lt-clamp1">{p.title}</div>}
        {p && (p.subtitle || p.episodeNum) && <div className="lt-muted lt-clamp1 nwp-sub">{p.subtitle ?? p.episodeNum}</div>}
        {p && <div className="lt-prog nwp-progress"><i style={{ width: pct }} /></div>}
      </div>
      <div className="nwp-then">
        {next && <><div className="lt-dim nwp-then-at">Then at {fmtTime(next.start)}</div><div className="lt-clamp1 nwp-then-title">{next.title}</div></>}
      </div>
      <div className="nwp-actions">
        <Link to={`/live/${channel.id}`} className="btn btn-primary btn-sm focusable"><IconPlay size={14} />Watch</Link>
        {canRecord && p && (
          <button type="button" className="btn btn-sm focusable" disabled={!!rec || schedule.isPending} aria-label={`Record ${p.title}`} onClick={() => schedule.mutate(p.id)}>
            <svg width="14" height="14" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="6" fill="#ff453a" /></svg>
            {rec ? 'Recording' : 'Record'}
          </button>
        )}
      </div>
    </div>
  );
}

/** One network: its channels with what is on now and next, and the other networks to jump to. */
export default function LiveNetwork() {
  const { id = '' } = useParams();
  const [category, setCategory] = useState<string | null>(null);
  const [search, setSearch] = useState('');
  const q = useDeferredValue(search);
  // A page of channels at a time: IPTV.org alone has 11,000
  const pages = useNetworkPages(id, { category, q });
  const { isLoading, error } = pages;
  const net = pages.data?.pages[0];
  const channels = useMemo(() => pages.data?.pages.flatMap((p) => p.channels) ?? [], [pages.data]);
  const more = useCallback(() => {
    if (pages.hasNextPage && !pages.isFetchingNextPage) void pages.fetchNextPage();
  }, [pages]);
  const sentinel = useInfiniteSentinel(!!pages.hasNextPage, pages.isFetchingNextPage, more, channels.length);
  // the categories are the network's, whatever is picked (the first page of the unfiltered list)
  const [cats, setCats] = useState<{ id: string; list: NonNullable<typeof net>['categories'] }>({ id: '', list: [] });
  if (net?.categories && !category && !q && cats.id !== id) setCats({ id, list: net.categories });
  const categories = cats.id === id ? cats.list ?? [] : [];
  const { data: all } = useNetworks();
  const { data: status } = useLiveStatus();
  const [starred, toggleStar] = useFavouriteNetworks();
  const now = useNow();
  usePageTitle(net?.name ?? 'Live TV');
  const art = channels.map((c) => airing(c, now)?.icon).find(Boolean) ?? null;
  useAmbient(art, null);

  if (error) {
    return (
      <div className="page-error">
        <p>{(error as Error).message || 'Could not load this network.'}</p>
        <Link to="/live" className="btn focusable">Back to Live TV</Link>
      </div>
    );
  }
  const on = starred.includes(id);
  return (
    <div className="livetv nwp" style={{ '--nw': net?.colour ?? 'var(--accent)' } as CSSProperties}>
      <div className="nwp-glow" aria-hidden="true" />
      <Link to="/live" className="lt-muted nwp-crumb focusable">Live TV › Networks</Link>
      <header className="nwp-head">
        {net ? <NetworkMark network={net} className="nwp-logo" /> : <Skel style={{ width: 120, height: 64 }} />}
        <div className="nwp-name">
          <h1>{net?.name ?? ' '}</h1>
          <p className="lt-muted">{net ? `${net.channelCount.toLocaleString()} ${net.channelCount === 1 ? 'channel' : 'channels'} · ${net.onNowCount.toLocaleString()} on now` : ' '}</p>
        </div>
        <div className="nwp-head-actions">
          <button type="button" className="btn focusable" aria-pressed={on} onClick={() => toggleStar(id)}>{on ? 'Favourited' : 'Favourite network'}</button>
          <Link to={`/live?view=guide&network=${encodeURIComponent(id)}`} className="btn focusable">Open in guide</Link>
        </div>
      </header>
      {all && all.length > 1 && (
        <nav className="chips nwp-switch" aria-label="Networks">
          {all.map((n) => (
            <Link key={n.id} to={`/live/network/${encodeURIComponent(n.id)}`} className={`chip focusable ${n.id === id ? 'is-on' : ''}`} aria-current={n.id === id ? 'page' : undefined}>
              <NetworkMark network={n} className="nwp-pill-logo" />{n.name}
            </Link>
          ))}
        </nav>
      )}
      {(categories.length > 1 || (net?.channelCount ?? 0) > 30) && (
        <div className="nwp-filters">
          <input type="search" className="field focusable" placeholder={`Find a channel in ${net?.name ?? 'this network'}`} aria-label="Find a channel" value={search} onChange={(e) => setSearch(e.target.value)} />
          {categories.length > 1 && (
            <div className="chips" role="group" aria-label="Categories">
              <button type="button" className={`chip focusable ${!category ? 'is-on' : ''}`} aria-pressed={!category} onClick={() => setCategory(null)}>All</button>
              {[...categories.filter((c) => c.name !== GEO_BLOCKED).slice(0, 24), ...categories.filter((c) => c.name === GEO_BLOCKED)].map((c) => (
                <button key={c.name} type="button" className={`chip focusable ${category === c.name ? 'is-on' : ''}`} aria-pressed={category === c.name} onClick={() => setCategory(category === c.name ? null : c.name)}>
                  {c.name} <span className="lt-dim">{c.count.toLocaleString()}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}
      <section className="ltv-sec" aria-labelledby="nwp-on">
        <h2 id="nwp-on" className="row-title">{category ?? 'On now'}{(category || q) && net?.total !== undefined ? <span className="lt-dim"> · {net.total.toLocaleString()}</span> : null}</h2>
        {isLoading && Array.from({ length: 4 }, (_, i) => <Skel key={i} style={{ height: 120, borderRadius: 24 }} />)}
        <div className="nwp-rows">{channels.map((c) => <OnNowRow key={c.id} channel={c} now={now} canRecord={status?.canRecord ?? true} />)}</div>
        <div ref={sentinel} aria-hidden="true" />
        {pages.isFetchingNextPage && <p className="empty">Loading more channels…</p>}
        {net && channels.length === 0 && <p className="empty">{q ? `No channel matches “${q}”.` : 'No channels here.'}</p>}
      </section>
    </div>
  );
}
