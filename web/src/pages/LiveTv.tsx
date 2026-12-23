import { ChannelLogo } from '../livetv/ChannelLogo';
import { HealthDot } from '../livetv/HealthDot';
import { useCallback, useDeferredValue, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { channelSource, fmtDay, fmtTime, GEO_BLOCKED, useChannelPages, useGuide, useLiveStatus, useNetworks, useToggleFavourite, type Channel, type Programme } from '../api/livetv';
import { useInfiniteSentinel } from './media/useInfiniteSentinel';
import { Skel } from '../components/Skeleton';
import { StopNotice } from '../components/StopNotice';
import { GuideGrid } from '../livetv/GuideGrid';
import { NetworksView } from '../livetv/NetworksView';
import { ProgrammeSheet } from '../livetv/ProgrammeSheet';
import { floorToStep, progressAt } from '../lib/guide';
import { usePageTitle } from '../lib/usePageTitle';
import { usePageState } from '../lib/pageState';

const HOUR = 3600_000;

function ChannelList({ channels, onWatch }: { channels: Channel[]; onWatch: (c: Channel) => void }) {
  const fav = useToggleFavourite();
  const now = Date.now();
  return (
    <ul className="tv-list">
      {channels.map((c) => (
        <li key={c.id} className="tv-item">
          <button type="button" className="tv-chan focusable" onClick={() => onWatch(c)}>
            <span className="tv-num">{c.number}</span>
            <span className="tv-logo"><ChannelLogo channel={c} fallback={c.name.slice(0, 2)} /></span>
            <span className="tv-text">
              <span className="tv-name"><HealthDot health={c.health} />{c.name}{c.hd && <i className="tv-hd">HD</i>}{c.region && <i className="tv-region">{c.region}</i>}<i className="tv-region tv-source">{channelSource(c)}</i></span>
              <span className="tv-now">{c.now ? c.now.title : 'No guide data'}</span>
              {c.now && <span className="tv-bar" aria-hidden="true"><i style={{ width: `${progressAt(c.now, now) * 100}%` }} /></span>}
              {c.next && <span className="tv-next">Next {fmtTime(c.next.start)} · {c.next.title}</span>}
            </span>
          </button>
          <button type="button" className="icon-btn tv-fav focusable" aria-pressed={c.favourite} aria-label={c.favourite ? `Remove ${c.name} from favourites` : `Add ${c.name} to favourites`} onClick={() => fav.mutate({ id: c.id, on: !c.favourite })}>
            {c.favourite ? '★' : '☆'}
          </button>
        </li>
      ))}
    </ul>
  );
}

export default function LiveTv() {
  usePageTitle('Live TV');
  const [params, setParams] = useSearchParams();
  // Networks is the front page of Live TV; the guide and the plain list are a tab away.
  const view = params.get('view') === 'channels' ? 'channels' : params.get('view') === 'guide' ? 'guide' : 'networks';
  const favOnly = params.get('fav') === '1';
  const networkId = params.get('network');
  // Feeds that only play in another country are hidden unless this is picked.
  const geoOnly = params.get('geo') === '1';
  const navigate = useNavigate();
  const { data: status } = useLiveStatus();
  const { data: networks, isLoading: netsLoading, error } = useNetworks();
  const [search, setSearch] = useState(() => params.get('q') ?? '');
  const q = useDeferredValue(search);
  // Searching from the networks page lists the matching channels from every network.
  const searching = view === 'networks' && q.trim().length > 0;
  // Channels a page at a time (a server can have 20,000 of them), only for the list and the guide.
  const pages = useChannelPages({ network: networkId, fav: favOnly, q, category: geoOnly ? GEO_BLOCKED : null }, view !== 'networks' || searching);
  const list = useMemo(() => pages.data?.pages.flatMap((p) => p.items) ?? [], [pages.data]);
  const total = pages.data?.pages[0]?.total ?? 0;
  const more = useCallback(() => {
    if (pages.hasNextPage && !pages.isFetchingNextPage) void pages.fetchNextPage();
  }, [pages]);
  const sentinel = useInfiniteSentinel(!!pages.hasNextPage, pages.isFetchingNextPage, more, list.length);
  const [dayOffset, setDayOffset] = usePageState('dayOffset', 0);
  const [sel, setSel] = useState<{ p: Programme; c: Channel } | null>(null);

  const startMs = useMemo(() => {
    if (dayOffset === 0) return floorToStep(Date.now() - HOUR);
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return d.getTime() + dayOffset * 24 * HOUR;
  }, [dayOffset]);
  const endMs = startMs + 24 * HOUR;
  const ids = useMemo(() => list.map((c) => c.id), [list]);
  const guide = useGuide(new Date(startMs).toISOString(), new Date(endMs).toISOString(), view === 'guide', ids);

  const channelCount = networks?.reduce((n, x) => n + x.channelCount, 0) ?? 0;
  const networkName = networkId ? networks?.find((n) => n.id === networkId)?.name ?? 'Network' : null;
  const watch = useCallback((c: Channel) => navigate(`/live/${c.id}`), [navigate]);
  const closeSheet = useCallback(() => setSel(null), []);
  const set = (k: string, v: string | null) => {
    const next = new URLSearchParams(params);
    if (v) next.set(k, v);
    else next.delete(k);
    setParams(next, { replace: true });
  };

  // Switching tabs keeps the favourites filter but drops a network filter (it belongs to the guide).
  const setView = (v: string | null) => {
    const next = new URLSearchParams(params);
    if (v) next.set('view', v);
    else next.delete('view');
    if (v !== 'guide' && v !== 'channels') next.delete('network');
    setParams(next, { replace: true });
  };

  if (error) return <div className="page-error"><p>Could not load live TV: {(error as Error).message}</p></div>;
  const loading = view === 'networks' && !searching ? netsLoading : pages.isLoading;
  const empty = !netsLoading && channelCount === 0;
  const count = (n: number) => `${n.toLocaleString()} ${n === 1 ? 'channel' : 'channels'}`;
  return (
    <div className="livetv">
      <StopNotice />
      <div className="lib-head">
        <div className="lib-title">
          <h1>Live TV</h1>
          <span>{view === 'networks' ? (networks ? `${networks.length} ${networks.length === 1 ? 'network' : 'networks'} · ${count(channelCount)} · on now across free-to-air and your own channels` : ' ') : pages.data ? (q || networkName || favOnly ? `${count(total)} of ${channelCount.toLocaleString()}` : count(total)) : ' '}{view !== 'networks' && status?.tuners.length && status.tuners.length <= 6 ? ` · ${status.tuners.map((t) => `${t.name} ${t.inUse}/${t.tunerCount}`).join(' · ')}` : ''}</span>
        </div>
        <div className="chips">
          <button type="button" className={`chip focusable ${view === 'networks' ? 'is-on' : ''}`} aria-pressed={view === 'networks'} onClick={() => setView(null)}>Networks</button>
          <button type="button" className={`chip focusable ${view === 'guide' ? 'is-on' : ''}`} aria-pressed={view === 'guide'} onClick={() => setView('guide')}>Guide</button>
          <button type="button" className={`chip focusable ${view === 'channels' ? 'is-on' : ''}`} aria-pressed={view === 'channels'} onClick={() => setView('channels')}>Channels</button>
          {view !== 'networks' && <button type="button" className={`chip focusable ${favOnly ? 'is-on' : ''}`} aria-pressed={favOnly} onClick={() => set('fav', favOnly ? null : '1')}>Favourites</button>}
          {view !== 'networks' && <button type="button" className={`chip focusable ${geoOnly ? 'is-on' : ''}`} aria-pressed={geoOnly} title="Channels that only play in another country" onClick={() => set('geo', geoOnly ? null : '1')}>{GEO_BLOCKED}</button>}
          {view !== 'networks' && networkName && <button type="button" className="chip focusable is-on" aria-label={`Showing ${networkName} only: show every network`} onClick={() => set('network', null)}>{networkName} ✕</button>}
          {view === 'guide' && (
            <>
              <button type="button" className={`chip focusable ${dayOffset === 0 ? 'is-on' : ''}`} onClick={() => setDayOffset(0)}>Today</button>
              <button type="button" className={`chip focusable ${dayOffset === 1 ? 'is-on' : ''}`} onClick={() => setDayOffset(1)}>{fmtDay(Date.now() + 24 * HOUR)}</button>
            </>
          )}
          <Link to="/recordings" className="chip focusable">Recordings</Link>
        </div>
      </div>
      {!empty && (
        <div className="tv-search">
          <input
            type="search"
            className="field focusable"
            placeholder="Find a channel by name or number"
            aria-label="Find a channel"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
      )}
      {loading && <div className="tv-list">{Array.from({ length: 8 }, (_, i) => <Skel key={i} style={{ height: 72, borderRadius: 14 }} />)}</div>}
      {empty && <p className="empty">No channels yet. Add a tuner under Server admin, then refresh the guide.</p>}
      {!loading && !empty && (view !== 'networks' || searching) && pages.data && list.length === 0 && (
        <p className="empty">{q ? `No channel matches “${q}”.` : favOnly ? 'No favourite channels yet. Star a channel to see it here.' : 'No channels here.'}</p>
      )}
      {view === 'networks' && !searching && networks && networks.length > 0 && <NetworksView networks={networks} status={status} />}
      {searching && pages.data && list.length > 0 && <p className="search-status">{count(total)} matching “{q.trim()}”</p>}
      {list.length > 0 && (view === 'channels' || searching) && (
        <>
          <ChannelList channels={list} onWatch={watch} />
          <div ref={sentinel} aria-hidden="true" />
          {pages.isFetchingNextPage && <p className="empty">Loading more channels…</p>}
        </>
      )}
      {list.length > 0 && view === 'guide' && (
        <GuideGrid channels={list} guide={guide.data} startMs={startMs} endMs={endMs} onSelect={(p, c) => setSel({ p, c })} onWatch={watch} onNearEnd={more} />
      )}
      {sel && <ProgrammeSheet programme={sel.p} channel={sel.c} status={status} onClose={closeSheet} onWatch={watch} />}
    </div>
  );
}
