import { useEffect } from 'react';
import { NavLink } from 'react-router-dom';
import { useHome, useLibraries } from '../api/hooks';
import { Menu } from '../components/Menu';
import { IconChevronDown } from '../components/Icons';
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

/** Phone: All / Shows / Movies as plain text tabs, then the rest of the library. */
function HomeTabs() {
  const { data: libs } = useLibraries();
  const shows = libs?.find((l) => l.kind === 'shows');
  const movies = libs?.find((l) => l.kind === 'movies');
  const others = (libs ?? []).filter((l) => l.count > 0 && l.id !== shows?.id && l.id !== movies?.id);
  return (
    <nav className="home-tabs" aria-label="Home sections">
      <NavLink to="/" end className="ttab focusable">All</NavLink>
      {shows && <NavLink to={`/library/${shows.id}`} className="ttab focusable">Shows</NavLink>}
      {movies && <NavLink to={`/library/${movies.id}`} className="ttab focusable">Movies</NavLink>}
      {others.length > 0 && (
        <Menu
          heading="Categories"
          showHeading={false}
          className="libs"
          align="start"
          items={others.map((l) => ({ key: l.id, label: l.name, href: `/library/${l.id}` }))}
          button={({ props }) => <button type="button" className="ttab ttab-select focusable" {...props}>Categories<IconChevronDown size={14} /></button>}
        />
      )}
    </nav>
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
  // Home shows one Top 10 (the country's first); the rest are in New & Hot.
  const top = (data.charts ?? []).find((c) => c.items.length > 0);
  return (
    <div className="home">
      {mode === 'mobile' && <HomeTabs />}
      {data.hero ? <Hero hero={data.hero} /> : <div className="hero-empty" />}
      {top && <ChartRow chart={top} href="/new" />}
      {data.rows.map((r) => <RowView key={r.id} row={r} caption={mode === 'desktop'} />)}
      {!data.hero && data.rows.length === 0 && <p className="empty">Nothing here yet. Add a source and Tachyon will index it.</p>}
    </div>
  );
}
