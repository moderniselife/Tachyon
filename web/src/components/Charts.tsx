import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { chartTrailer, type Chart, type ChartItem } from '../api/charts';
import { useRequestsStatus } from '../api/requests';
import { Row } from './Cards';
import { RequestRow } from './NotInLibrary';
import { TrailerModal } from './TrailerModal';

function ChartCard({ item, onPick }: { item: ChartItem; onPick: (i: ChartItem) => void }) {
  const label = `${item.rank}. ${item.title}${item.season ? `, ${item.season}` : ''}${item.titleId ? '' : ', not in the library'}`;
  return (
    <button type="button" className="chart-card focusable" aria-label={label} onClick={() => onPick(item)}>
      <span className="chart-rank" aria-hidden="true">{item.rank}</span>
      <span className="chart-poster">
        {item.poster ? <img src={item.poster} alt="" loading="lazy" /> : <span className="chart-noart">{item.title}</span>}
        {!item.titleId && <span className="chart-badge">Not here yet</span>}
      </span>
    </button>
  );
}

/** What the library doesn't have: its poster and story, the trailer, and Request. */
export function ChartDetail({ item, onClose }: { item: ChartItem; onClose: () => void }) {
  const reqs = useRequestsStatus();
  const [trailer, setTrailer] = useState<string | null>(null);
  const [noTrailer, setNoTrailer] = useState(false);
  const playTrailer = () => {
    chartTrailer(item).then((t) => setTrailer(t.key), () => setNoTrailer(true));
  };
  return (
    <div className="chart-detail-wrap" role="dialog" aria-modal="true" aria-label={item.title} onClick={onClose}>
      <div className="chart-detail glass" onClick={(e) => e.stopPropagation()}>
        {item.backdrop && <img className="chart-detail-bg" src={item.backdrop} alt="" />}
        <div className="chart-detail-body">
          <ul className="req-list">
            <RequestRow
              h={{ mediaType: item.mediaType, tmdbId: item.tmdbId, title: item.title, year: item.year, overview: item.overview, poster: item.poster, status: 'none', titleId: null }}
              canRequest={!!reqs.data?.canRequest}
            />
          </ul>
          <div className="chart-detail-acts">
            <button type="button" className="btn focusable" onClick={playTrailer} disabled={noTrailer}>{noTrailer ? 'No trailer found' : 'Watch trailer'}</button>
            <button type="button" className="btn focusable" onClick={onClose} autoFocus>Close</button>
          </div>
          {!reqs.data?.enabled && <p className="req-meta">Requests aren't set up on this server, so ask the admin to add it.</p>}
        </div>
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
