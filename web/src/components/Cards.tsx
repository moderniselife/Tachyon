import { useRowImpressions } from '../lib/impressions';
import { useRef, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import type { EpisodeCard, TitleCard } from '../api/types';
import { fmtLeft } from '../lib/format';
import { isEpisode } from '../api/types';
import { Art } from './Art';
import { usePageScrollX } from '../lib/pageState';
import { Badge } from './Badge';
import { Skel } from './Skeleton';
import { IconChevronRight, IconChevronDown, IconInfo } from './Icons';
import { PlayLink } from './PlayLink';
import { useSettings } from '../lib/settings';
import { useMarks, useToggleWatchlist } from '../api/hooks';
import { TitlePlayChip } from './PlayChips';
import type { Pill } from '../lib/searchMix';

export function titleHref(t: TitleCard): string {
  return isEpisode(t) ? `/title/${t.showId}` : `/title/${t.id}`;
}

/** 16:9 continue-watching card with progress bar. Playable items start playback directly. */
export function LandscapeCard({ item }: { item: TitleCard | EpisodeCard }) {
  const ep = isEpisode(item) ? item : null;
  const name = ep ? ep.showTitle : item.title;
  const left = ep ? fmtLeft(ep.durationMs, ep.positionMs) : '';
  const sub = ep ? ep.code : item.meta;
  const label = `${ep ? `${name}, ${ep.code}` : name}${left ? `, ${left}` : ''}`;
  const inner = (
    <>
      <Art art={item.art} variant="thumb" title={name} className="card-art" titleClassName="card-art-title" width={640}>
        {item.progress != null && item.progress > 0 && (
          <div className="pbar" aria-hidden="true">
            <i style={{ width: `${Math.round(Math.min(1, item.progress) * 100)}%` }} />
          </div>
        )}
      </Art>
      <span className="card-name">{name}</span>
      <div className="card-meta">
        <span>{sub}</span>
        <span>{left}</span>
      </div>
    </>
  );
  const card = item.playable ? (
    <PlayLink id={item.id} className="card card-land" aria-label={label} data-title={ep ? ep.showId : item.id}>{inner}</PlayLink>
  ) : (
    <Link to={titleHref(item)} className="card card-land" aria-label={label} data-title={ep ? ep.showId : item.id}>{inner}</Link>
  );
  // Only a card that resumes playback needs the extra way in: the others already open the page.
  if (!item.playable) return card;
  // The (i) sits beside the card, not inside it: a link can't hold a link.
  return (
    <div className="card-land-wrap">
      {card}
      <Link to={titleHref(item)} className="card-info focusable" aria-label={`More about ${name}`} title="More info">
        <IconInfo size={18} />
      </Link>
    </div>
  );
}

/** The "+" on a poster: add to or remove from the watchlist. */
function WatchlistButton({ id }: { id: string }) {
  const { data } = useMarks();
  const toggle = useToggleWatchlist();
  const on = data?.watchlist.includes(id) ?? false;
  return (
    <button
      type="button"
      className={`mark-btn ${on ? 'is-on' : ''}`}
      aria-label={on ? 'Remove from watchlist' : 'Add to watchlist'}
      aria-pressed={on}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        toggle.mutate({ id, on: !on });
      }}
    >
      {on ? '✓' : '+'}
    </button>
  );
}

/** 2:3 poster. `caption` adds name and meta underneath (library grid). */
/** A category page's line under a poster: "Series · 2024", "Film · 2023" (the poster carries the name). */
export const kindYear = (t: TitleCard) => [t.kind === 'show' ? 'Series' : t.kind === 'movie' ? 'Film' : null, t.year].filter(Boolean).join(' · ');

export function PosterCard({ item, caption = false, badge = true, tag, line, pill }: { item: TitleCard; caption?: boolean; badge?: boolean; tag?: string; line?: string; pill?: Pill }) {
  return (
    <Link to={titleHref(item)} className={`card card-poster ${caption ? 'has-caption' : ''}`} aria-label={`${item.title}${item.meta ? `, ${item.meta}` : ''}${tag ? `, ${tag}` : ''}${pill ? ', in the library' : ''}`} data-title={item.kind === 'movie' || item.kind === 'show' ? item.id : undefined}>
      <Art art={item.art} variant="poster" title={item.title} className="card-art" titleClassName="card-art-title" width={360}>
        {badge && item.badge && !tag && <Badge badge={item.badge} className="card-badge" />}
        {tag && <span className="card-tag" aria-hidden="true">{tag}</span>}
        {pill === 'play' && <TitlePlayChip item={item} />}
        {(item.kind === 'movie' || item.kind === 'show') && <WatchlistButton id={item.id} />}
        {item.progress != null && item.progress > 0 && item.progress < 1 && (
          <div className="pbar" aria-hidden="true">
            <i style={{ width: `${Math.round(item.progress * 100)}%` }} />
          </div>
        )}
      </Art>
      {line !== undefined ? (
        <span className="card-sub">{line}</span>
      ) : caption && (
        <>
          <span className="card-name">{item.title}</span>
          <span className="card-sub">{item.meta}</span>
        </>
      )}
    </Link>
  );
}

export function LandscapeSkeleton() {
  return (
    <div className="card card-land" aria-hidden="true">
      <Skel className="card-art" />
      <div className="card-meta"><Skel className="card-sk-sub" style={{ width: 70, margin: 0 }} /><Skel className="card-sk-sub" style={{ width: 50, margin: 0 }} /></div>
    </div>
  );
}

export function PosterSkeleton({ caption = false }: { caption?: boolean }) {
  return (
    <div className={`card card-poster ${caption ? 'has-caption' : ''}`} aria-hidden="true">
      <Skel className="card-art" />
      {caption && (
        <>
          <Skel className="card-sk-name" />
          <Skel className="card-sk-sub" />
        </>
      )}
    </div>
  );
}

/** Horizontally scrolling row with a heading. */
export function Row({ title, id, children, className = '', href, subtitle }: { title: string; id: string; children: ReactNode; className?: string; href?: string; subtitle?: string }) {
  const scroller = useRef<HTMLDivElement>(null);
  usePageScrollX(id, scroller);
  const { mode } = useSettings();
  // what this row showed, and what happened with it (recommendations learn from it)
  useRowImpressions(scroller, id);
  const by = (dir: 1 | -1) => {
    const el = scroller.current;
    if (!el) return;
    const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    el.scrollBy({ left: dir * el.clientWidth * 0.85, behavior: reduce ? 'auto' : 'smooth' });
  };
  return (
    <section className={`row ${className}`} aria-labelledby={`row-${id}`}>
      {/* The row's title is its "See all", as on the Apple TV app. */}
      <h2 id={`row-${id}`} className="row-title">
        {href ? <Link to={href} className="row-title-link focusable">{title}<IconChevronRight size={16} /></Link> : title}
      </h2>
      {subtitle && <p className="row-why">{subtitle}</p>}
      <div className="row-wrap">
        <div className="row-scroll" ref={scroller}>{children}</div>
        {mode === 'desktop' && (
          <>
            <button type="button" className="row-nav row-nav-prev focusable" aria-label={`Scroll ${title} left`} onClick={() => by(-1)} tabIndex={-1}><IconChevronDown style={{ transform: 'rotate(90deg)' }} /></button>
            <button type="button" className="row-nav row-nav-next focusable" aria-label={`Scroll ${title} right`} onClick={() => by(1)} tabIndex={-1}><IconChevronDown style={{ transform: 'rotate(-90deg)' }} /></button>
          </>
        )}
      </div>
    </section>
  );
}
