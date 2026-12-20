import { Link, useNavigate, useParams } from 'react-router-dom';
import { mediaUrl } from '../api/client';
import { usePerson } from '../api/hooks';
import type { FilmographyItem } from '../api/types';
import { IconBack } from '../components/Icons';
import { RichText } from '../components/RichText';
import { PosterCard } from '../components/Cards';
import { usePageTitle } from '../lib/usePageTitle';
import { usePageState } from '../lib/pageState';

type Dept = 'all' | 'cast' | 'crew';

function lifespan(birthday: string | null, deathday: string | null): string {
  const year = (d: string | null) => (d ? d.slice(0, 4) : '');
  if (!birthday) return '';
  return deathday ? `${year(birthday)} to ${year(deathday)}` : `Born ${birthday}`;
}

function creditLine(i: FilmographyItem): string {
  return [i.year ? String(i.year) : '', i.character ? `as ${i.character}` : i.job ?? ''].filter(Boolean).join(' · ');
}

function OtherCredit({ i }: { i: FilmographyItem }) {
  const poster = mediaUrl(i.poster, 160);
  return (
    <li className="credit-row">
      {poster ? <img src={poster} alt="" loading="lazy" className="credit-poster" /> : <span className="credit-poster credit-poster-empty" aria-hidden="true" />}
      <span className="credit-title">{i.title}</span>
      <span className="credit-sub">{creditLine(i)}</span>
    </li>
  );
}

export default function Person() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const { data: p, isError, refetch } = usePerson(id);
  const [dept, setDept] = usePageState<Dept>('dept', 'all');
  usePageTitle(p?.name);
  if (isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn't load this person.</p>
        <button type="button" className="btn focusable" onClick={() => void refetch()}>Try again</button>
      </div>
    );
  }
  const keep = (i: FilmographyItem) => dept === 'all' || i.department === dept;
  const inLib = (p?.filmography.inLibrary ?? []).filter(keep);
  const notIn = (p?.filmography.notInLibrary ?? []).filter(keep);
  const photo = mediaUrl(p?.photo ?? null, 480);
  return (
    <div className="person-page">
      <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={18} />Back</button>
      <header className="person-head">
        {photo ? <img className="person-photo" src={photo} alt={p?.name ?? ''} /> : <div className="person-photo person-photo-empty" aria-hidden="true">{p?.name ? p.name.trim().slice(0, 1).toUpperCase() : ''}</div>}
        <div className="person-info">
          <h1>{p?.name ?? ' '}</h1>
          {p && (
            <p className="person-meta">
              {[p.knownForDepartment, lifespan(p.birthday, p.deathday), p.placeOfBirth].filter(Boolean).join(' · ')}
            </p>
          )}
          <RichText blocks={p?.biographyRich} fallback={p?.biography} className="tp-overview person-bio" />
        </div>
      </header>

      <div className="chips" role="group" aria-label="Show credits as">
        {(['all', 'cast', 'crew'] as const).map((d) => (
          <button key={d} type="button" className={`pill focusable ${dept === d ? 'is-on' : ''}`} aria-pressed={dept === d} onClick={() => setDept(d)}>
            {d === 'all' ? 'All' : d === 'cast' ? 'Acting' : 'Crew'}
          </button>
        ))}
      </div>

      <section aria-labelledby="in-library">
        <h2 id="in-library" className="row-title">In your library</h2>
        {p && inLib.length === 0 && <p className="empty">Nothing by {p.name} in your library yet.</p>}
        <div className="grid">
          {inLib.map((i, n) => i.card && (
            <div key={`${i.titleId}-${n}`} className="credit-card">
              <PosterCard item={i.card} caption />
              <span className="credit-sub">{creditLine(i)}</span>
            </div>
          ))}
        </div>
      </section>

      {notIn.length > 0 && (
        <section aria-labelledby="not-in-library">
          <h2 id="not-in-library" className="row-title">Not in library</h2>
          <ul className="credit-list">{notIn.map((i, n) => <OtherCredit key={`${i.kind}-${i.tmdbId}-${n}`} i={i} />)}</ul>
        </section>
      )}
      {p && p.knownFor.length > 0 && (
        <p className="person-known">Known for: {p.knownFor.map((k, i) => <span key={`${k.kind}-${k.tmdbId}`}>{i > 0 && ', '}{k.titleId ? <Link to={`/title/${k.titleId}`}>{k.title}</Link> : k.title}</span>)}</p>
      )}
    </div>
  );
}
