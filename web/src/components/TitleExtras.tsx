import { Link } from 'react-router-dom';
import { mediaUrl } from '../api/client';
import type { Credit, ExternalRatings, TitleCard, TitleFacts } from '../api/types';
import { useSettings } from '../lib/settings';
import { factRows } from '../lib/titleFacts';
import { PosterCard, Row } from './Cards';

function Avatar({ name, photo }: { name: string; photo: string | null }) {
  const src = mediaUrl(photo, 160);
  return src ? <img className="cast-photo" src={src} alt="" loading="lazy" /> : <span className="cast-photo cast-initial" aria-hidden="true">{name.slice(0, 1)}</span>;
}

function CastCard({ c }: { c: Credit }) {
  const body = (
    <>
      <Avatar name={c.name} photo={c.photo} />
      <span className="cast-name">{c.name}</span>
      {(c.character || c.job) && <span className="cast-role">{c.character ?? c.job}</span>}
    </>
  );
  const { mode } = useSettings();
  // On a TV every card takes focus, so Down can always reach the row and the page scrolls to it.
  return c.personId ? <Link to={`/people/${c.personId}`} className="cast-card focusable">{body}</Link> : <div className="cast-card focusable" tabIndex={mode === 'tv' ? 0 : undefined}>{body}</div>;
}

/** Billed cast, each linking to their page. */
export function CastRow({ cast }: { cast: Credit[] }) {
  if (cast.length === 0) return null;
  return <Row title="Cast" id="cast" className="row-inline">{cast.map((c) => <CastCard key={`${c.personId ?? c.name}`} c={c} />)}</Row>;
}

/** "Directed by ..." lines, linking to people pages. */
export function CrewLine({ crew }: { crew: Credit[] }) {
  const groups = new Map<string, Credit[]>();
  for (const c of crew) {
    const job = c.job ?? 'Crew';
    groups.set(job, [...(groups.get(job) ?? []), c]);
  }
  const rows = [...groups.entries()].filter(([job]) => ['Director', 'Creator', 'Writer', 'Screenplay'].includes(job));
  if (rows.length === 0) return null;
  return (
    <dl className="crew-line">
      {rows.map(([job, people]) => (
        <div key={job}>
          <dt>{job}{people.length > 1 ? 's' : ''}</dt>
          <dd>{people.map((p, i) => <span key={`${p.personId ?? p.name}-${i}`}>{i > 0 && ', '}{p.personId ? <Link to={`/people/${p.personId}`}>{p.name}</Link> : p.name}</span>)}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Keywords as chips that search the library for that keyword. */
export function KeywordChips({ keywords }: { keywords: string[] }) {
  if (keywords.length === 0) return null;
  return (
    <div className="keyword-chips" role="list" aria-label="Keywords">
      {keywords.slice(0, 14).map((k) => <Link key={k} role="listitem" to={`/search?q=${encodeURIComponent(k)}`} className="chip focusable">{k}</Link>)}
    </div>
  );
}

export function MoreLikeThis({ items }: { items: TitleCard[] }) {
  if (items.length === 0) return null;
  return <Row title="More like this" id="more-like-this">{items.map((t) => <PosterCard key={t.id} item={t} caption />)}</Row>;
}

/** IMDb, Rotten Tomatoes and Metacritic scores. */
export function RatingsBar({ ratings }: { ratings?: ExternalRatings }) {
  if (!ratings) return null;
  const items: [string, string][] = [];
  if (ratings.tmdb != null) items.push(['TMDB', `${ratings.tmdb.toFixed(1)}/10`]);
  if (ratings.imdb != null) items.push(['IMDb', `${ratings.imdb.toFixed(1)}/10`]);
  if (ratings.rottenTomatoes != null) items.push(['Rotten Tomatoes', `${ratings.rottenTomatoes}%`]);
  if (ratings.metacritic != null) items.push(['Metacritic', `${ratings.metacritic}`]);
  if (items.length === 0) return null;
  return (
    <ul className="ext-ratings" aria-label="Ratings">
      {items.map(([name, value]) => <li key={name}><span className="ext-rating-value">{value}</span><span className="ext-rating-name">{name}</span></li>)}
    </ul>
  );
}

/** The "About" block: status, networks, studios, languages, countries and the IMDb link. */
export function FactsBlock({ facts }: { facts?: TitleFacts }) {
  const { mode } = useSettings();
  const rows = factRows(facts);
  if (rows.length === 0) return null;
  // On a TV each line takes focus: Down with nothing focusable below the buttons went nowhere, so the
  // page never scrolled to About. Elsewhere the page scrolls by itself and static text isn't a tab stop.
  const stop = mode === 'tv' ? { tabIndex: 0, className: 'about-stop focusable' } : {};
  return (
    <section className="about" aria-labelledby="about-title">
      <h2 id="about-title" className="row-title">About</h2>
      <dl className="about-list">
        {rows.map((r) => (
          <div key={r.label} {...stop}>
            <dt>{r.label}</dt>
            <dd>{r.href ? <a href={r.href} target="_blank" rel="noopener noreferrer" className="focusable">{r.value}</a> : r.value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
