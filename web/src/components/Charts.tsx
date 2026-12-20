import { useNavigate } from 'react-router-dom';
import type { Chart, ChartItem } from '../api/charts';
import { tmdbHref } from '../api/tmdb';
import { chartBadge } from '../lib/chartRequest';
import { Row } from './Cards';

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

/** New & Hot on the Top 10 tab, on this chart's service and kind (shows or films). */
export function chartHref(c: Chart): string {
  const q = new URLSearchParams({ tab: 'top', service: c.service ?? c.id });
  if (c.id.endsWith('-films')) q.set('kind', 'films');
  return `/new?${q.toString()}`;
}

/** A chart as a row of ranked posters. In the library: opens the title. Not: its full page, with Trailer and Request. */
export function ChartRow({ chart, href }: { chart: Chart; href?: string }) {
  const navigate = useNavigate();
  const pick = (i: ChartItem) => navigate(i.titleId ? `/title/${i.titleId}` : tmdbHref(i.mediaType, i.tmdbId));
  return (
      <Row id={`chart-${chart.id}`} title={chart.name} className="row-chart" href={href}>
        {chart.items.map((it) => <ChartCard key={`${it.rank}-${it.mediaType}-${it.tmdbId}`} item={it} onPick={pick} />)}
      </Row>
  );
}
