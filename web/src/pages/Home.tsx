import { useEffect } from 'react';
import { useHome } from '../api/hooks';
import type { Row as RowT } from '../api/types';
import { Hero, HeroSkeleton } from '../components/Hero';
import { ChartRow } from '../components/Charts';
import { LandscapeCard, LandscapeSkeleton, PosterCard, PosterSkeleton, Row } from '../components/Cards';
import { useSettings } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';

function RowView({ row, caption }: { row: RowT; caption: boolean }) {
  if (row.items.length === 0) return null;
  return (
    <Row id={row.id} title={row.title} className={`row-${row.style}`}>
      {row.items.map((it) =>
        row.style === 'landscape' ? <LandscapeCard key={it.id} item={it} /> : <PosterCard key={it.id} item={it} caption={caption} />,
      )}
    </Row>
  );
}

export default function Home() {
  const { data, isError, refetch } = useHome();
  const { mode } = useSettings();
  usePageTitle('Home');
  const ready = !!data;
  // On TV the primary action starts focused so the D-pad has somewhere to begin.
  useEffect(() => {
    if (mode === 'tv' && ready) document.querySelector<HTMLElement>('.hero-play')?.focus({ preventScroll: true });
  }, [mode, ready]);
  if (isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn't load your home screen.</p>
        <button type="button" className="btn focusable" onClick={() => void refetch()}>Try again</button>
      </div>
    );
  }
  if (!data) {
    return (
      <div className="home" aria-busy="true">
        <HeroSkeleton />
        <section className="row row-landscape" aria-hidden="true">
          <div className="skel skel-text row-title-sk" />
          <div className="row-wrap"><div className="row-scroll">{Array.from({ length: 5 }, (_, i) => <LandscapeSkeleton key={i} />)}</div></div>
        </section>
        <section className="row row-poster" aria-hidden="true">
          <div className="skel skel-text row-title-sk" />
          <div className="row-wrap"><div className="row-scroll">{Array.from({ length: 9 }, (_, i) => <PosterSkeleton key={i} />)}</div></div>
        </section>
      </div>
    );
  }
  return (
    <div className="home">
      {data.hero ? <Hero hero={data.hero} /> : <div className="hero-empty" />}
      {/* Continue watching (when there is one), then what's hot on the streaming services, then the rest */}
      {data.rows.slice(0, data.rows[0]?.style === 'landscape' ? 1 : 0).map((r) => <RowView key={r.id} row={r} caption={mode === 'desktop'} />)}
      {(data.charts ?? []).map((c) => <ChartRow key={c.id} chart={c} />)}
      {data.rows.slice(data.rows[0]?.style === 'landscape' ? 1 : 0).map((r) => <RowView key={r.id} row={r} caption={mode === 'desktop'} />)}
      {!data.hero && data.rows.length === 0 && <p className="empty">Nothing here yet. Add a source and Tachyon will index it.</p>}
    </div>
  );
}
