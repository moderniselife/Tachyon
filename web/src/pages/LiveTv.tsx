import { ChannelLogo } from '../livetv/ChannelLogo';
import { useCallback, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { fmtDay, fmtTime, useChannels, useGuide, useLiveStatus, useNetworks, useToggleFavourite, type Channel, type Programme } from '../api/livetv';
import { Skel } from '../components/Skeleton';
import { GuideGrid } from '../livetv/GuideGrid';
import { NetworksView } from '../livetv/NetworksView';
import { ProgrammeSheet } from '../livetv/ProgrammeSheet';
import { floorToStep, progressAt } from '../lib/guide';
import { usePageTitle } from '../lib/usePageTitle';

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
              <span className="tv-name">{c.name}{c.hd && <i className="tv-hd">HD</i>}</span>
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
  const navigate = useNavigate();
  const { data: status } = useLiveStatus();
  const { data: channels, isLoading, error } = useChannels();
  const { data: networks } = useNetworks();
  const [dayOffset, setDayOffset] = useState(0);
  const [sel, setSel] = useState<{ p: Programme; c: Channel } | null>(null);

  const startMs = useMemo(() => {
    if (dayOffset === 0) return floorToStep(Date.now() - HOUR);
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return d.getTime() + dayOffset * 24 * HOUR;
  }, [dayOffset]);
  const endMs = startMs + 24 * HOUR;
  const guide = useGuide(new Date(startMs).toISOString(), new Date(endMs).toISOString(), view === 'guide');

  const list = useMemo(() => (channels ?? []).filter((c) => (!favOnly || c.favourite) && (!networkId || c.network?.id === networkId)), [channels, favOnly, networkId]);
  const networkName = networkId ? networks?.find((n) => n.id === networkId)?.name ?? channels?.find((c) => c.network?.id === networkId)?.network?.name ?? 'Network' : null;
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
  const empty = !isLoading && (channels?.length ?? 0) === 0;
  return (
    <div className="livetv">
      <div className="lib-head">
        <div className="lib-title">
          <h1>Live TV</h1>
          <span>{view === 'networks' ? (channels && networks ? `${networks.length} ${networks.length === 1 ? 'network' : 'networks'} · ${channels.length} channels · on now across free-to-air and your own channels` : ' ') : channels ? `${channels.length} channels` : ' '}{view !== 'networks' && status?.tuners.length ? ` · ${status.tuners.map((t) => `${t.name} ${t.inUse}/${t.tunerCount}`).join(' · ')}` : ''}</span>
        </div>
        <div className="chips">
          <button type="button" className={`chip focusable ${view === 'networks' ? 'is-on' : ''}`} aria-pressed={view === 'networks'} onClick={() => setView(null)}>Networks</button>
          <button type="button" className={`chip focusable ${view === 'guide' ? 'is-on' : ''}`} aria-pressed={view === 'guide'} onClick={() => setView('guide')}>Guide</button>
          <button type="button" className={`chip focusable ${view === 'channels' ? 'is-on' : ''}`} aria-pressed={view === 'channels'} onClick={() => setView('channels')}>Channels</button>
          {view !== 'networks' && <button type="button" className={`chip focusable ${favOnly ? 'is-on' : ''}`} aria-pressed={favOnly} onClick={() => set('fav', favOnly ? null : '1')}>Favourites</button>}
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
      {isLoading && <div className="tv-list">{Array.from({ length: 8 }, (_, i) => <Skel key={i} style={{ height: 72, borderRadius: 14 }} />)}</div>}
      {empty && <p className="empty">No channels yet. Add a tuner under Server admin, then refresh the guide.</p>}
      {!isLoading && !empty && view !== 'networks' && list.length === 0 && <p className="empty">No favourite channels yet. Star a channel to see it here.</p>}
      {view === 'networks' && channels && channels.length > 0 && <NetworksView channels={channels} networks={networks} status={status} />}
      {list.length > 0 && view === 'channels' && <ChannelList channels={list} onWatch={watch} />}
      {list.length > 0 && view === 'guide' && (
        <GuideGrid channels={list} guide={guide.data} startMs={startMs} endMs={endMs} onSelect={(p, c) => setSel({ p, c })} onWatch={watch} />
      )}
      {sel && <ProgrammeSheet programme={sel.p} channel={sel.c} status={status} onClose={closeSheet} onWatch={watch} />}
    </div>
  );
}
