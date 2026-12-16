import { useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { chartTrailer, useCharts, useSetWanted, type Chart, type ChartItem } from '../api/charts';
import { tmdbHref } from '../api/tmdb';
import { chartRequestState } from '../lib/chartRequest';
import { statusLabel, useMyRequests, useRequestsStatus, type MediaRequest } from '../api/requests';
import { ChartRow } from '../components/Charts';
import { Row } from '../components/Cards';
import { IconBell, IconChevronDown, IconPlay, IconPlus } from '../components/Icons';
import { Menu } from '../components/Menu';
import { TrailerModal } from '../components/TrailerModal';
import { useSettings } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';
import { ChipBar, ComingSoon, ForYou, useForYouChips } from './NewHotForYou';

/** What a request's state looks like as a dot and a few words. */
export function requestState(r: Pick<MediaRequest, 'status'>): { dot: string; label: string } {
  const dot = r.status === 'available' ? 'var(--ready)' : r.status === 'pending' ? 'var(--wait)' : r.status === 'declined' || r.status === 'failed' ? 'var(--ink-3)' : 'var(--accent)';
  return { dot, label: r.status === 'available' ? 'Ready to watch' : statusLabel[r.status] ?? r.status };
}

/** One chart as a numbered list (phones): Play when it's here, otherwise Request and Trailer. */
function ChartList({ chart, onTrailer }: { chart: Chart; onTrailer: (i: ChartItem) => void }) {
  const reqs = useRequestsStatus();
  const list = useSetWanted();
  return (
    <ol className="nh-list">
      {chart.items.map((it) => {
        const st = chartRequestState(it);
        return (
        <li key={`${it.rank}-${it.mediaType}-${it.tmdbId}`} className="nh-item">
          <span className="nh-rankart">
            <span className={`nh-rank${it.rank >= 10 ? ' is-two' : ''}`} aria-hidden="true">{it.rank}</span>
            {it.titleId ? (
              <Link to={`/title/${it.titleId}`} className="nh-poster focusable" aria-label={it.title}>{it.poster && <img src={it.poster} alt="" loading="lazy" />}</Link>
            ) : (
              <Link to={tmdbHref(it.mediaType, it.tmdbId)} className="nh-poster focusable" aria-label={`${it.title}: details`}>{it.poster && <img src={it.poster} alt="" loading="lazy" />}</Link>
            )}
          </span>
          <div className="nh-text">
            <strong>{it.title}</strong>
            <span className="nh-meta">{[it.season ?? (it.mediaType === 'tv' ? 'Series' : 'Film'), it.year, !it.titleId && st.requested === 'none' && st.onList ? 'On your list' : null].filter(Boolean).join(' · ')}</span>
            <div className="nh-acts">
              {it.titleId ? (
                <>
                  <Link to={`/play/${it.titleId}`} className="btn btn-primary btn-sm focusable"><IconPlay size={13} />Play</Link>
                  <span className="dot-label"><i style={{ background: 'var(--ready)' }} />In your library</span>
                </>
              ) : (
                <>
                  {st.requested === 'mine' ? (
                    <span className="dot-label"><i style={{ background: 'var(--ready)' }} />Requested</span>
                  ) : st.requested === 'others' ? (
                    st.onList ? (
                      <span className="dot-label"><i style={{ background: 'var(--ready)' }} />Requested · Notifying you</span>
                    ) : (
                      <button type="button" className="btn btn-primary btn-sm focusable" aria-label={`${it.title} is requested: notify me when it's here`} disabled={list.isPending} onClick={() => list.mutate({ item: it, on: true })}><IconBell size={13} />Notify me</button>
                    )
                  ) : (
                    reqs.data?.canRequest && <Link to={tmdbHref(it.mediaType, it.tmdbId)} className="btn btn-primary btn-sm focusable"><IconPlus size={13} />Request</Link>
                  )}
                  <button type="button" className="btn btn-text btn-sm focusable" onClick={() => onTrailer(it)}><IconPlay size={12} />Trailer</button>
                </>
              )}
            </div>
          </div>
        </li>
        );
      })}
    </ol>
  );
}

/** Your requests, newest first, each with where it's up to. */
export function RequestedList() {
  const { data, isLoading } = useMyRequests('mine');
  const items = data?.items ?? [];
  if (isLoading) return <p className="empty">Loading…</p>;
  if (items.length === 0) return <p className="empty">Nothing requested yet. Find something in the Top 10 and press Request: Tachyon tells you when it's ready.</p>;
  return (
    <ul className="nh-reqs">
      {items.map((r) => {
        const s = requestState(r);
        return (
          <li key={r.id} className="nh-req">
            {/* the poster and name open the title (here) or its full page (not yet) */}
            <Link to={r.titleId ? `/title/${r.titleId}` : tmdbHref(r.mediaType, r.tmdbId)} className="nh-req-open focusable">{reqInfo(r, s)}</Link>
            {r.titleId && r.status === 'available' && <Link to={`/play/${r.titleId}`} className="btn btn-primary btn-sm focusable"><IconPlay size={13} />Play</Link>}
          </li>
        );
      })}
    </ul>
  );
}

function reqInfo(r: MediaRequest, s: { dot: string; label: string }) {
  return (
    <>
      <span className="nh-req-poster" aria-hidden="true">{r.poster && <img src={r.poster} alt="" loading="lazy" />}</span>
      <span className="nh-text">
        <strong>{r.title}</strong>
        <span className="dot-label"><i style={{ background: s.dot }} />{s.label}{r.detail && r.status !== 'available' ? ` · ${r.detail}` : ''}</span>
      </span>
    </>
  );
}

export default function NewHot() {
  usePageTitle('New & Hot');
  const { mode } = useSettings();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const tab = (['top', 'soon', 'requested'] as const).find((t) => t === params.get('tab')) ?? 'foryou';
  const region = params.get('region') ?? undefined;
  const chip = params.get('chip') ?? 'all';
  const forYou = useForYouChips(chip, region);
  const { data } = useCharts(true, region);
  const reqs = useRequestsStatus();
  const charts = useMemo(() => (data?.charts ?? []).filter((c) => c.items.length > 0), [data]);
  // one chip per service (Netflix has a chart for shows and one for films)
  const services = useMemo(() => {
    const seen: { key: string; label: string }[] = [];
    for (const c of charts) {
      const key = c.service ?? c.id;
      if (!seen.some((s) => s.key === key)) seen.push({ key, label: c.service ? c.name.replace(/^(Top 10 (shows|films) on |Popular (shows |films )?on )/, '').replace(/ in .*$/, '') : c.name });
    }
    return seen;
  }, [charts]);
  const service = params.get('service') ?? services[0]?.key;
  const films = params.get('kind') === 'films';
  const ofService = charts.filter((c) => (c.service ?? c.id) === service);
  const chart = ofService.find((c) => c.id.endsWith(films ? '-films' : '-shows')) ?? ofService[0];
  const set = (k: string, v: string | null) => {
    const next = new URLSearchParams(params);
    if (v == null) next.delete(k);
    else next.set(k, v);
    setParams(next, { replace: true });
  };
  const [trailer, setTrailer] = useState<{ key: string; title: string } | null>(null);
  const open = (i: ChartItem) => navigate(tmdbHref(i.mediaType, i.tmdbId));
  const playTrailer = (it: ChartItem) => chartTrailer(it).then((t) => setTrailer({ key: t.key, title: it.title }), () => open(it));
  const pick = (i: ChartItem) => (i.titleId ? navigate(`/title/${i.titleId}`) : open(i));
  const regionName = data?.regions?.find((r) => r.code === data.region)?.name ?? data?.region ?? '';
  const others = charts.filter((c) => c !== chart);
  return (
    <div className="newhot">
      <header className="nh-head">
        <div className="nh-titleline">
          <h1 className="page-title">New &amp; Hot</h1>
          {tab !== 'requested' && (data?.regions?.length ?? 0) > 1 && (
            <Menu
              heading="Country"
              showHeading={false}
              align="end"
              items={(data?.regions ?? []).map((r) => ({ key: r.code, label: r.name, selected: r.code === data?.region, onSelect: () => set('region', r.code) }))}
              button={({ props }) => <button type="button" className="nh-country focusable" {...props}>{regionName}<IconChevronDown size={14} /></button>}
            />
          )}
        </div>
        <div className="ttabs nh-tabs" role="tablist" aria-label="New and Hot">
          <button type="button" role="tab" aria-selected={tab === 'foryou'} className="ttab focusable" onClick={() => set('tab', null)}>For you</button>
          <button type="button" role="tab" aria-selected={tab === 'top'} className="ttab focusable" onClick={() => set('tab', 'top')}>Top 10</button>
          <button type="button" role="tab" aria-selected={tab === 'soon'} className="ttab focusable" onClick={() => set('tab', 'soon')}>Coming soon</button>
          {reqs.data?.enabled && <button type="button" role="tab" aria-selected={tab === 'requested'} className="ttab focusable" onClick={() => set('tab', 'requested')}>Requested</button>}
        </div>
        {(tab === 'foryou' || tab === 'soon') && <ChipBar data={forYou.data} chip={chip} onChip={(c) => set('chip', c === 'all' ? null : c)} />}
        {tab === 'top' && (
          <div className="nh-filters">
            <div className="nh-filter-line">
              {ofService.length > 1 && (
                <span className="nh-kind">
                  <button type="button" className={`ttab focusable ${!films ? 'active' : ''}`} onClick={() => set('kind', null)}>Shows</button>
                  <span aria-hidden="true">·</span>
                  <button type="button" className={`ttab focusable ${films ? 'active' : ''}`} onClick={() => set('kind', 'films')}>Films</button>
                </span>
              )}
            </div>
            <div className="nh-chips" role="group" aria-label="Service">
              {services.map((s) => (
                <button key={s.key} type="button" aria-pressed={s.key === service} className="svc-chip focusable" onClick={() => set('service', s.key)}>{s.label}</button>
              ))}
            </div>
          </div>
        )}
      </header>
      {tab === 'requested' ? (
        <RequestedList />
      ) : tab === 'foryou' ? (
        <ForYou chip={chip} region={region} />
      ) : tab === 'soon' ? (
        <ComingSoon chip={chip} region={region} />
      ) : !chart ? (
        <p className="empty">{data?.building ? 'Getting the charts…' : 'No charts yet. An admin can turn them on in Admin › Top 10 charts.'}</p>
      ) : (
        <>
          {chart.week && <p className="nh-note">{chart.kind === 'official' ? `The service's own Top 10, week of ${new Date(chart.week).toLocaleDateString(undefined, { day: 'numeric', month: 'short' })}` : ''}</p>}
          {mode === 'mobile' ? <ChartList chart={chart} onTrailer={playTrailer} /> : <ChartRow chart={chart} />}
          {(chart.related?.length ?? 0) > 0 && (
            <Row id="nh-related" title={`Because ${chart.items[0].title} is #1: like it, and already here`} className="row-landscape">
              {chart.related!.map((it) => (
                <button key={`${it.rank}-${it.mediaType}-${it.tmdbId}`} type="button" className="card card-land focusable" onClick={() => pick(it)}>
                  <span className="card-art" style={{ background: `center / cover no-repeat url(${it.backdrop ?? it.poster ?? ''})` }} />
                  <span className="card-name">{it.title}</span>
                </button>
              ))}
            </Row>
          )}
          {mode !== 'mobile' && others.map((c) => <ChartRow key={c.id} chart={c} />)}
        </>
      )}
      {trailer && <TrailerModal keyId={trailer.key} title={trailer.title} onClose={() => setTrailer(null)} />}
    </div>
  );
}
