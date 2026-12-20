import { type MouseEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { useLibraries } from '../api/hooks';
import { MediaDiscover } from '../pages/media/Picks';
import { recordOpen, useDiscover, useNotInterested, withRequestRows, type DiscoverItem, type DiscoverPick, type DiscoverRow, type RequestRow, type RequestSuggestion } from '../api/taste';
import { tmdbHref } from '../api/tmdb';
import { mediaUrl } from '../api/client';
import { Art } from './Art';
import { Badge } from './Badge';
import { PlayLink } from './PlayLink';
import { PosterSkeleton } from './Cards';
import { IconClose, IconInfo, IconPlay, IconShuffle } from './Icons';
import { usePageState } from '../lib/pageState';

/** The line under a card that says why it's there. */
function Why({ text }: { text?: string | null }) {
  if (!text) return null;
  return <span className="why"><i aria-hidden="true" />{text}</span>;
}

function Poster({ item }: { item: DiscoverItem }) {
  return (
    <Link to={`/title/${item.id}`} className="card card-poster has-caption disc-card focusable" onClick={() => recordOpen(item.id)} aria-label={`${item.title}${item.reason ? `, ${item.reason}` : ''}`}>
      <Art art={item.art} variant="poster" title={item.title} className="card-art" titleClassName="card-art-title" width={360}>
        {item.badge && <Badge badge={item.badge} className="card-badge" />}
      </Art>
      <span className="card-name">{item.title}</span>
      {item.reason ? <Why text={item.reason} /> : <span className="card-sub">{item.meta}</span>}
    </Link>
  );
}

function Landscape({ item }: { item: DiscoverItem }) {
  return (
    <Link to={`/title/${item.id}`} className="card card-land disc-card focusable" onClick={() => recordOpen(item.id)} aria-label={`${item.title}${item.reason ? `, ${item.reason}` : ''}`}>
      <Art art={item.art} variant="backdrop" title={item.title} className="card-art" titleClassName="card-art-title" width={640} />
      <span className="card-name">{item.title}</span>
      {item.reason ? <Why text={item.reason} /> : <span className="card-sub">{item.meta}</span>}
    </Link>
  );
}

function DiscoverRowView({ row }: { row: DiscoverRow }) {
  return (
    <section className="disc-row" aria-labelledby={`disc-${row.id}`}>
      <div className="disc-row-head">
        <h2 id={`disc-${row.id}`}>{row.title}</h2>
        {row.subtitle && <span className="disc-row-sub">{row.subtitle}</span>}
      </div>
      <div className={`disc-scroll ${row.style === 'landscape' ? 'is-land' : ''}`}>
        {row.items.map((it) => (row.style === 'landscape' ? <Landscape key={it.id} item={it} /> : <Poster key={it.id} item={it} />))}
      </div>
    </section>
  );
}

/** A title the server doesn't have: opens its page, where it can be requested. */
function RequestPoster({ item }: { item: RequestSuggestion }) {
  const kind = item.mediaType === 'tv' ? 'Series' : 'Film';
  const sub = item.requested ? 'Requested' : [item.year, kind].filter(Boolean).join(' · ');
  return (
    <Link to={tmdbHref(item.mediaType, item.tmdbId)} className="card card-poster has-caption disc-card disc-request focusable" aria-label={`${item.title}, not on the server${item.requested ? ', requested' : ', can be requested'}`}>
      <Art art={{ poster: item.poster, backdrop: null, thumb: null, bg: '#1c1f27', ink: '#f2f3f5' }} variant="poster" title={item.title} className="card-art" titleClassName="card-art-title" width={360}>
        <span className="card-badge disc-request-badge">{item.requested ? 'Requested' : 'Request'}</span>
      </Art>
      <span className="card-name">{item.title}</span>
      <span className="card-sub">{sub}</span>
    </Link>
  );
}

function RequestRowView({ row }: { row: RequestRow }) {
  return (
    <section className="disc-row" aria-labelledby={`disc-${row.id}`}>
      <div className="disc-row-head">
        <h2 id={`disc-${row.id}`}>{row.title}</h2>
        <span className="disc-row-sub">{row.subtitle}</span>
      </div>
      <div className="disc-scroll">
        {row.items.map((it) => <RequestPoster key={`${it.mediaType}-${it.tmdbId}`} item={it} />)}
      </div>
    </section>
  );
}

function Pick({ pick, onNext, busy }: { pick: DiscoverPick; onNext: () => void; busy: boolean }) {
  const notInterested = useNotInterested();
  const navigate = useNavigate();
  const backdrop = mediaUrl(pick.art.backdrop ?? pick.art.poster, 1280);
  const logo = mediaUrl(pick.logo ?? null, 600);
  // Clicking the card itself (not one of its buttons) opens the title's page.
  const open = (e: MouseEvent<HTMLElement>) => {
    if (e.defaultPrevented || (e.target as HTMLElement).closest('a, button')) return;
    recordOpen(pick.id);
    navigate(`/title/${pick.id}`);
  };
  return (
    <article className="disc-pick is-clickable" aria-labelledby="disc-pick-title" aria-busy={busy} onClick={open}>
      {backdrop && <img className="disc-pick-art" src={backdrop} alt="" />}
      <div className="disc-pick-shade" aria-hidden="true" />
      <div className="disc-pick-text">
        <span className="disc-pick-label">Tonight’s pick</span>
        <h2 id="disc-pick-title" className="disc-pick-title">{logo ? <img src={logo} alt={pick.title} className="disc-pick-logo" /> : pick.title}</h2>
        <Why text={[pick.reason, pick.meta].filter(Boolean).join(' · ')} />
        {pick.overview && <p className="disc-pick-overview">{pick.overview}</p>}
        <div className="disc-pick-actions">
          {pick.playable && <PlayLink id={pick.id} className="btn btn-primary focusable"><IconPlay size={20} />Play</PlayLink>}
          <button type="button" className="btn focusable" onClick={onNext}><IconShuffle size={18} />Something else</button>
          <Link to={`/title/${pick.id}`} className="btn btn-icon focusable" aria-label={`More about ${pick.title}`} title="More info" onClick={() => recordOpen(pick.id)}><IconInfo size={20} /></Link>
          <button type="button" className="btn btn-icon focusable" aria-label="Not interested" title="Not interested" onClick={() => { notInterested.mutate(pick.id); onNext(); }}><IconClose size={18} /></button>
        </div>
      </div>
    </article>
  );
}

/** What Search looks through: films and shows, music, audiobooks or e-books. */
export type DiscoverKind = 'video' | 'music' | 'audiobook' | 'ebook';

/** The kinds this server has libraries for, with their chip labels (films and shows always). */
export function useSearchKinds(): [DiscoverKind, string][] {
  const { data: libraries } = useLibraries();
  const hasMusic = !!libraries?.some((l) => l.kind === 'music');
  const hasBooks = !!libraries?.some((l) => l.kind === 'books');
  return [['video', 'Films & shows'], ...(hasMusic ? [['music', 'Music'] as [DiscoverKind, string]] : []), ...(hasBooks ? [['audiobook', 'Audiobooks'] as [DiscoverKind, string], ['ebook', 'E-books'] as [DiscoverKind, string]] : [])];
}

/** The chips that choose what Search looks through. They stay while typing. */
export function SearchKinds({ kinds, kind, onKind }: { kinds: [DiscoverKind, string][]; kind: DiscoverKind; onKind: (k: DiscoverKind) => void }) {
  if (kinds.length < 2) return null;
  return (
    <div className="disc-chips" role="group" aria-label="What to search">
      {kinds.map(([k, label]) => (
        <button key={k} type="button" className={`chip focusable ${kind === k ? 'is-on' : ''}`} aria-pressed={kind === k} onClick={() => onKind(k)}>{label}</button>
      ))}
    </div>
  );
}

/** Search before anything is typed: a page of suggestions built from the profile's taste. */
export function Discover({ kind: shown }: { kind: DiscoverKind }) {
  const [pick, setPick] = usePageState('discoverPick', 0);
  const [genre, setGenre] = usePageState<string | null>('discoverGenre', null);
  const d = useDiscover(pick, genre);
  const page = d.data;
  const choose = (g: string | null) => {
    setGenre(g);
    setPick(0);
  };
  const surprise = () => {
    const gs = page?.genres ?? [];
    if (gs.length) choose(gs[Math.floor(Math.random() * gs.length)].id);
    setPick(Math.floor(Math.random() * 12));
  };
  return (
    <div className="discover">
      {(shown === 'music' || shown === 'audiobook' || shown === 'ebook') && <MediaDiscover media={shown} />}
      {shown === 'video' && <>
      <div className="disc-chips" role="group" aria-label="Narrow by genre">
        <button type="button" className={`chip focusable ${genre === null ? 'is-on' : ''}`} aria-pressed={genre === null} onClick={() => choose(null)}>For you</button>
        {(page?.genres ?? []).map((g) => (
          <button key={g.id} type="button" className={`chip focusable ${genre === g.id ? 'is-on' : ''}`} aria-pressed={genre === g.id} onClick={() => choose(g.id)}>{g.name}</button>
        ))}
        <button type="button" className="chip focusable" onClick={surprise}><IconShuffle size={15} />Surprise me</button>
      </div>
      {d.isError && <p className="empty" role="alert">Discover didn’t load. Check the connection and try again.</p>}
      {!page && !d.isError && (
        <div className="disc-loading" aria-busy="true">
          <div className="disc-pick is-skeleton" />
          <div className="disc-scroll">{Array.from({ length: 7 }, (_, i) => <PosterSkeleton key={i} caption />)}</div>
        </div>
      )}
      {page?.pick && <Pick pick={page.pick} busy={d.isFetching} onNext={() => setPick((p) => p + 1)} />}
      {page && !page.personalised && (
        <p className="search-note">A shuffle of your library for now. Heart what you love, or <Link to="/taste" className="focusable">tell us your taste</Link>, and this gets better.</p>
      )}
      {page && withRequestRows(page).map((r) => (r.kind === 'library' ? <DiscoverRowView key={r.row.id} row={r.row} /> : <RequestRowView key={r.row.id} row={r.row} />))}
      </>}
    </div>
  );
}
