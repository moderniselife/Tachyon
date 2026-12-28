import { TunePrompt } from '../components/TunePrompt';
import { WhatToWatchCard } from '../components/WhatToWatchCard';
import { Fragment, useEffect, useState } from 'react';
import { Link, NavLink } from 'react-router-dom';
import { useHome, useLibraries } from '../api/hooks';
import { mediaUrl } from '../api/client';
import { categoryHref, type Band, type Moods, type RowAbout } from '../api/categories';
import { tmdbHref } from '../api/tmdb';
import type { RequestSuggestion } from '../api/taste';
import { IconChevronDown } from '../components/Icons';
import type { Row as RowT, TitleCard } from '../api/types';
import { Art } from '../components/Art';
import { CategorySheet } from '../components/CategorySheet';
import { Hero, HeroSkeleton } from '../components/Hero';
import { ChartRow, chartHref } from '../components/Charts';
import { LandscapeCard, LandscapeSkeleton, PosterCard, PosterSkeleton, Row } from '../components/Cards';
import { useSettings } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';

/** A title the server doesn't have, among a row's cards: its page, where it can be requested. */
function RequestCard({ item }: { item: RequestSuggestion }) {
  return (
    <Link to={tmdbHref(item.mediaType, item.tmdbId)} className="card card-poster focusable" aria-label={`${item.title}, not on the server${item.requested ? ', requested' : ', can be requested'}`}>
      <Art art={{ poster: item.poster, backdrop: null, thumb: null, bg: '#1c1f27', ink: '#f2f3f5' }} variant="poster" title={item.title} className="card-art" titleClassName="card-art-title" width={360}>
        <span className="card-tag" aria-hidden="true">{item.requested ? 'Requested' : 'Request'}</span>
      </Art>
    </Link>
  );
}

function RowView({ row, about, caption, tv }: { row: RowT; about?: RowAbout; caption: boolean; tv: boolean }) {
  if (row.items.length === 0) return null;
  // on a TV, category rows are wide stills (the design's TV Home)
  const land = row.style === 'landscape' || (tv && row.id.startsWith('category:'));
  const extra = land ? [] : about?.requests ?? [];
  const cards = row.items.map((it) =>
    land ? (
      <LandscapeCard key={it.id} item={it} />
    ) : (
      <PosterCard key={it.id} item={it as TitleCard} caption={caption} tag={about?.tags?.[it.id]} />
    ),
  );
  // a title to request goes after the third card
  if (extra.length > 0) cards.splice(Math.min(3, cards.length), 0, ...extra.map((r) => <RequestCard key={`req-${r.mediaType}-${r.tmdbId}`} item={r} />));
  return (
    <Row id={row.id} title={row.title} subtitle={about?.subtitle} href={about?.category ? categoryHref(about.category) : undefined} className={`row-${land ? 'landscape' : row.style}`}>
      {cards}
    </Row>
  );
}

/** "In the mood for something…": a tile per mood, each opening its category. */
function MoodTiles({ moods }: { moods: Moods }) {
  return (
    <section className="moods" aria-labelledby="moods-title">
      <h2 id="moods-title" className="row-title">{moods.title}</h2>
      <div className="moods-grid">
        {moods.tiles.map((t) => {
          const poster = mediaUrl(t.art?.poster ?? null, 240);
          return (
            <Link key={t.category} to={categoryHref(t.category)} className="mood focusable" style={{ background: t.color }}>
              {poster && <img src={poster} alt="" className="mood-art" />}
              <span className="mood-shade" aria-hidden="true" />
              <span className="mood-name">{t.name}</span>
            </Link>
          );
        })}
      </div>
    </section>
  );
}

/** A collection shown big: its own backdrop, a few titles and a way into all of it. */
function BandView({ band }: { band: Band }) {
  const wide = mediaUrl(band.backdrop ?? null, 1600);
  return (
    <section className="band" aria-labelledby="band-title">
      {wide && <img src={wide} alt="" className="band-art" />}
      <div className="band-shade" aria-hidden="true" />
      <div className="band-text">
        <span className="band-eyebrow">{band.eyebrow}</span>
        <h2 id="band-title">{band.title}</h2>
        <p>{band.subtitle}</p>
      </div>
      <div className="band-items">
        {band.items.map((it) => (
          <Link key={it.id} to={`/title/${it.id}`} className="band-item focusable" aria-label={`${it.title}${band.details[it.id] ? `, ${band.details[it.id]}` : ''}`}>
            <Art art={it.art} variant="thumb" title={it.title} className="card-art band-item-art" titleClassName="card-art-title" width={480} />
            <span className="band-item-name">{it.title}</span>
            {band.details[it.id] && <span className="band-item-sub">{band.details[it.id]}</span>}
          </Link>
        ))}
      </div>
      <Link to={categoryHref(band.category)} className="band-all focusable">See the collection</Link>
    </section>
  );
}

/** All / Shows / Movies / Categories: pills on top of Home (the right of the billboard on big screens). */
function HomeChips() {
  const { data: libs } = useLibraries();
  const [sheet, setSheet] = useState(false);
  const shows = libs?.find((l) => l.kind === 'shows');
  const movies = libs?.find((l) => l.kind === 'movies');
  return (
    <>
      <nav className="home-chips" aria-label="Home filters">
        <NavLink to="/" end className="home-chip focusable">All</NavLink>
        {shows && <NavLink to={`/library/${shows.id}`} className="home-chip focusable">Shows</NavLink>}
        {movies && <NavLink to={`/library/${movies.id}`} className="home-chip focusable">Movies</NavLink>}
        <button type="button" className="home-chip focusable" aria-haspopup="dialog" onClick={() => setSheet(true)}>Categories<IconChevronDown size={14} /></button>
      </nav>
      {sheet && <CategorySheet onClose={() => setSheet(false)} />}
    </>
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
  const rows = data.rows;
  const afterContinue = rows[0]?.id === 'continue' && rows[0].items.length > 0;
  // the mood tiles and the band follow the row they name (the first category row)
  const anchor = data.moods?.after ?? data.band?.after;
  const anchored = !!anchor && rows.some((r) => r.id === anchor && r.items.length > 0);
  const extras = (
    <>
      {data.moods && <MoodTiles moods={data.moods} />}
      {data.band && <BandView band={data.band} />}
    </>
  );
  return (
    <div className="home">
      <HomeChips />
      <TunePrompt />
      {data.hero ? <Hero hero={data.hero} /> : <div className="hero-empty" />}
      <WhatToWatchCard />
      {/* Continue watching comes first, then the Top 10 */}
      {top && !afterContinue && <ChartRow chart={top} href={chartHref(top)} />}
      {rows.map((r, i) => (
        <Fragment key={r.id}>
          <RowView row={r} about={data.about?.[r.id]} caption={mode === 'desktop'} tv={mode === 'tv'} />
          {top && afterContinue && i === 0 && <ChartRow chart={top} href={chartHref(top)} />}
          {anchored && r.id === anchor && extras}
        </Fragment>
      ))}
      {!anchored && extras}
      {!data.hero && rows.length === 0 && <p className="empty">Nothing here yet. Add a source and Tachyon will index it.</p>}
    </div>
  );
}
