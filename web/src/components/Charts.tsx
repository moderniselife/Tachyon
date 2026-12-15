import { useEffect, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { chartTrailer, useSetWanted, type Chart, type ChartItem } from '../api/charts';
import { ApiError } from '../api/client';
import { useCreateRequest, useRequestsStatus, useShowSeasons } from '../api/requests';
import { chartBadge, chartRequestState } from '../lib/chartRequest';
import { Row } from './Cards';
import { SeasonChecklist } from './Missing';
import { TrailerModal } from './TrailerModal';

function ChartCard({ item, onPick }: { item: ChartItem; onPick: (i: ChartItem) => void }) {
  const label = `${item.rank}. ${item.title}${item.season ? `, ${item.season}` : ''}${item.titleId ? '' : `, ${chartBadge(item).toLowerCase()}`}`;
  return (
    <button type="button" className="chart-card focusable" aria-label={label} onClick={() => onPick(item)}>
      <span className="chart-rank" aria-hidden="true">{item.rank}</span>
      <span className="chart-poster">
        {item.poster ? <img src={item.poster} alt="" loading="lazy" /> : <span className="chart-noart">{item.title}</span>}
        {!item.titleId && <span className="chart-badge">{chartBadge(item)}</span>}
      </span>
    </button>
  );
}

/** What the library doesn't have: its poster and story, Request, and the trailer. */
export function ChartDetail({ item, onClose }: { item: ChartItem; onClose: () => void }) {
  const reqs = useRequestsStatus();
  const create = useCreateRequest();
  const list = useSetWanted();
  const [listed, setListed] = useState<boolean | undefined>(undefined);
  const [trailer, setTrailer] = useState<string | null>(null);
  const [noTrailer, setNoTrailer] = useState(false);
  const [pick, setPick] = useState(false);
  const show = item.mediaType === 'tv';
  const seasons = useShowSeasons(item.tmdbId, show && pick);
  const st = chartRequestState(item, create.data?.status, listed);
  const requested = st.requested !== 'none';
  const canRequest = !!reqs.data?.canRequest;
  const setList = (on: boolean) => {
    setListed(on);
    list.mutate({ item, on }, { onError: () => setListed(!on) });
  };
  const playTrailer = () => {
    chartTrailer(item).then((t) => setTrailer(t.key), () => setNoTrailer(true));
  };
  const request = () => {
    if (st.requested === 'others') return setList(true);
    if (show) return setPick((v) => !v);
    create.mutate({ mediaType: 'movie', tmdbId: item.tmdbId });
  };
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === 'Escape' && !trailer) onClose(); };
    window.addEventListener('keydown', k);
    return () => window.removeEventListener('keydown', k);
  }, [onClose, trailer]);
  return (
    <div className="cd-wrap" role="dialog" aria-modal="true" aria-labelledby="cd-title" onClick={onClose}>
      <div className="cd frost" onClick={(e) => e.stopPropagation()}>
        <span className="cd-grabber" aria-hidden="true" />
        <button type="button" className="cd-close focusable" aria-label="Close" onClick={onClose}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18" /></svg>
        </button>
        <div className="cd-head">
          <span className="cd-poster" aria-hidden="true">{item.poster && <img src={item.poster} alt="" />}</span>
          <div className="cd-text">
            <h2 id="cd-title">{item.title}</h2>
            <span className="cd-meta">{[item.season ?? (show ? 'Series' : 'Film'), item.year].filter(Boolean).join(' · ')}</span>
            <span className="dot-label"><i style={{ background: requested || st.onList ? 'var(--ready)' : 'var(--wait)' }} />{st.status}</span>
          </div>
        </div>
        {item.overview && <p className="cd-overview">{item.overview}</p>}
        <div className="cd-acts">
          {(canRequest || st.requested !== 'none') && (
            <button type="button" className="btn btn-primary btn-block focusable" disabled={st.primaryDone || create.isPending || list.isPending} aria-expanded={show && st.requested === 'none' ? pick : undefined} onClick={request} autoFocus>
              {create.isPending ? 'Requesting…' : st.requested === 'none' && show && pick ? 'Hide seasons' : st.primary}
            </button>
          )}
          <div className="cd-pair">
            <button type="button" className="btn btn-block focusable" aria-pressed={st.onList} onClick={() => setList(!st.onList)} disabled={list.isPending}>
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{st.onList ? <path d="M5 12.5l4.5 4.5L19 7.5" /> : <path d="M12 5v14M5 12h14" />}</svg>
              My List
            </button>
            <button type="button" className="btn btn-block focusable" onClick={playTrailer} disabled={noTrailer} autoFocus={!canRequest && st.requested === 'none'}>
              {noTrailer ? 'No trailer' : 'Trailer'}
            </button>
          </div>
        </div>
        {show && pick && st.requested === 'none' && (
          <div className="cd-seasons">
            {seasons.isPending && <p className="cd-note">Loading seasons…</p>}
            {seasons.isError && <p className="cd-note" role="alert">Couldn’t load the seasons.</p>}
            {seasons.data && <SeasonChecklist report={seasons.data} />}
          </div>
        )}
        {create.isError && <p className="cd-note" role="alert">{create.error instanceof ApiError ? create.error.message : 'The request didn’t go through.'}</p>}
        {list.isError && <p className="cd-note" role="alert">{list.error instanceof ApiError ? list.error.message : 'Your list didn’t change.'}</p>}
        {!requested && !st.onList && <p className="cd-note">My List: you’ll get a notification when it arrives.</p>}
        {reqs.data && !reqs.data.enabled && <p className="cd-note">Requests aren’t set up on this server: ask the admin to add it.</p>}
      </div>
      {trailer && <TrailerModal keyId={trailer} title={item.title} onClose={() => setTrailer(null)} />}
    </div>
  );
}

/** A chart as a row of ranked posters. In the library: opens the title. Not: details, trailer, Request. */
export function ChartRow({ chart, href }: { chart: Chart; href?: string }) {
  const navigate = useNavigate();
  const [open, setOpen] = useState<ChartItem | null>(null);
  const pick = (i: ChartItem) => (i.titleId ? navigate(`/title/${i.titleId}`) : setOpen(i));
  return (
    <>
      <Row id={`chart-${chart.id}`} title={chart.name} className="row-chart" href={href}>
        {chart.items.map((it) => <ChartCard key={`${it.rank}-${it.mediaType}-${it.tmdbId}`} item={it} onPick={pick} />)}
      </Row>
      {open && <ChartDetail item={open} onClose={() => setOpen(null)} />}
    </>
  );
}
