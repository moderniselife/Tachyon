import { ChannelLogo } from '../livetv/ChannelLogo';
import { useCallback, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { fmtDay, fmtTime, useChannels, useGuide, useLiveStatus, useToggleFavourite, type Channel, type Programme } from '../api/livetv';
import { Skel } from '../components/Skeleton';
import { GuideGrid } from '../livetv/GuideGrid';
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
  const view = params.get('view') === 'channels' ? 'channels' : 'guide';
  const favOnly = params.get('fav') === '1';
  const navigate = useNavigate();
  const { data: status } = useLiveStatus();
  const { data: channels, isLoading, error } = useChannels();
  const [dayOffset, setDayOffset] = useState(0);
  const [sel, setSel] = useState<{ p: Programme; c: Channel } | null>(null);

  const startMs = useMemo(() => {
    if (dayOffset === 0) return floorToStep(Date.now() - HOUR);
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return d.getTime() + dayOffset * 24 * HOUR;
  }, [dayOffset]);
  const endMs = startMs + 24 * HOUR;
  const guide = useGuide(new Date(startMs).toISOString(), new Date(endMs).toISOString());

  const list = useMemo(() => (channels ?? []).filter((c) => !favOnly || c.favourite), [channels, favOnly]);
  const watch = useCallback((c: Channel) => navigate(`/live/${c.id}`), [navigate]);
  const closeSheet = useCallback(() => setSel(null), []);
  const set = (k: string, v: string | null) => {
    const next = new URLSearchParams(params);
    if (v) next.set(k, v);
    else next.delete(k);
    setParams(next, { replace: true });
  };

  if (error) return <div className="page-error"><p>Could not load live TV: {(error as Error).message}</p></div>;
  const empty = !isLoading && (channels?.length ?? 0) === 0;
  return (
    <div className="livetv">
      <div className="lib-head">
        <div className="lib-title">
          <h1>Live TV</h1>
          <span>{channels ? `${channels.length} channels` : ' '}{status?.tuners.length ? ` · ${status.tuners.map((t) => `${t.name} ${t.inUse}/${t.tunerCount}`).join(' · ')}` : ''}</span>
        </div>
        <div className="chips">
          <button type="button" className={`chip focusable ${view === 'guide' ? 'is-on' : ''}`} onClick={() => set('view', null)}>Guide</button>
          <button type="button" className={`chip focusable ${view === 'channels' ? 'is-on' : ''}`} onClick={() => set('view', 'channels')}>Channels</button>
          <button type="button" className={`chip focusable ${favOnly ? 'is-on' : ''}`} aria-pressed={favOnly} onClick={() => set('fav', favOnly ? null : '1')}>Favourites</button>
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
      {!isLoading && !empty && list.length === 0 && <p className="empty">No favourite channels yet. Star a channel to see it here.</p>}
      {list.length > 0 && view === 'channels' && <ChannelList channels={list} onWatch={watch} />}
      {list.length > 0 && view === 'guide' && (
        <GuideGrid channels={list} guide={guide.data} startMs={startMs} endMs={endMs} onSelect={(p, c) => setSel({ p, c })} onWatch={watch} />
      )}
      {sel && <ProgrammeSheet programme={sel.p} channel={sel.c} status={status} onClose={closeSheet} onWatch={watch} />}
    </div>
  );
}
