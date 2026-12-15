// Mock of people pages and the deeper TMDB metadata on title pages (cast, trailers, keywords, ratings, more like this).
import * as db from './data';
import { MARKETING } from './marketing';
import type { Credit, FilmographyItem, MissingFilm, PersonDetail, TitleDetail } from '../api/types';

type Reply = { status: number; body?: unknown };

interface Person { id: string; name: string; dept: string; born: string; died?: string; place: string; bio: string; titles: string[]; directed?: string[] }

const PEOPLE: Person[] = [
  { id: '1', name: 'Amy Adams', dept: 'Acting', born: '1974-08-20', place: 'Vicenza, Italy', bio: 'An American actress known for drama and comedy alike.\n\nShe has been nominated for several Academy Awards.', titles: ['arrival', 'severance'] },
  { id: '2', name: 'Denis Villeneuve', dept: 'Directing', born: '1967-10-03', place: 'Gentilly, Quebec, Canada', bio: 'A Canadian film director and writer.', titles: [], directed: ['arrival', 'blade-runner-2049'] },
  { id: '3', name: 'Ryan Gosling', dept: 'Acting', born: '1980-11-12', place: 'London, Ontario, Canada', bio: 'A Canadian actor and musician.', titles: ['blade-runner-2049'] },
  { id: '4', name: 'Rumi Hiiragi', dept: 'Acting', born: '1987-08-01', place: 'Tokyo, Japan', bio: 'A Japanese actress and voice actress.', titles: ['spirited-away', 'one-piece'] },
  { id: '5', name: 'Hayao Miyazaki', dept: 'Directing', born: '1941-01-05', place: 'Tokyo, Japan', bio: 'A Japanese animator, director and manga artist.', titles: [], directed: ['spirited-away'] },
  { id: '6', name: 'Ben Whishaw', dept: 'Acting', born: '1980-10-14', place: 'Clifton, Bedfordshire, England', bio: 'An English actor.', titles: ['paddington-2'] },
];

const NOT_IN_LIBRARY: FilmographyItem[] = [
  { tmdbId: 900001, kind: 'movie', title: 'A Film You Do Not Own', year: 2019, poster: null, department: 'cast', character: 'Lead', job: null, titleId: null },
  { tmdbId: 900002, kind: 'show', title: 'A Series You Do Not Own', year: 2012, poster: null, department: 'crew', character: null, job: 'Producer', titleId: null },
];

export const MISSING_FILMS: MissingFilm[] = [
  { tmdbId: 78, title: 'Blade Runner', year: 1982, releaseDate: '1982-06-25', poster: null, overview: 'A blade runner must pursue replicants.' },
];

const byRole = (p: Person): { id: string; role: 'cast' | 'crew' }[] => [
  ...p.titles.map((id) => ({ id, role: 'cast' as const })),
  ...(p.directed ?? []).map((id) => ({ id, role: 'crew' as const })),
];

const toCredit = (p: Person, character: string | null, job: string | null): Credit => ({ personId: p.id, name: p.name, photo: null, character, job });

/** Extra fields of a title detail. */
export function extrasFor(def: db.Def): Partial<TitleDetail> {
  if (MARKETING) {
    const person = (name: string, character: string | null, job: string | null): Credit => ({ personId: null, name, photo: null, character, job });
    const credits: Record<string, { cast: Credit[]; crew: Credit[] }> = {
      sintel: { cast: [person('Halina Reijn', 'Sintel', null), person('Thom Hoffman', 'Shaman', null)], crew: [person('Colin Levy', null, 'Director')] },
      'tears-of-steel': { cast: [person('Derek de Lint', null, null), person('Sergio Hasselbaink', null, null), person('Vanja Rukavina', null, null)], crew: [person('Ian Hubert', null, 'Director')] },
    };
    return {
      cast: credits[def.id]?.cast ?? [],
      crew: credits[def.id]?.crew ?? [],
      keywords: def.genres.map((g) => g.toLowerCase()).concat('open movie').slice(0, 6),
      trailers: [],
      moreLikeThis: db.allDefs().filter((x) => x.id !== def.id && x.kind === def.kind).slice(0, 8).map(db.cardOf),
    };
  }
  const cast = PEOPLE.filter((p) => p.titles.includes(def.id)).map((p) => toCredit(p, 'Lead role', null));
  const crew = PEOPLE.filter((p) => p.directed?.includes(def.id)).map((p) => toCredit(p, null, def.kind === 'show' ? 'Creator' : 'Director'));
  const more = db.allDefs().filter((x) => x.id !== def.id && x.kind === def.kind && x.genres.some((g) => def.genres.includes(g))).slice(0, 8).map(db.cardOf);
  const hasRatings = def.kind === 'movie';
  return {
    cast: cast.length ? cast : [{ personId: null, name: 'Unlinked Actor', photo: null, character: 'Someone', job: null }],
    crew,
    keywords: [...def.genres.map((g) => g.toLowerCase()), 'based on novel', 'sequel'].slice(0, 6),
    trailers: [{ key: 'aqz-KE-bpKQ', name: 'Official Trailer', type: 'Trailer' }],
    facts: { tagline: 'Some stories take their time.', status: def.kind === 'show' ? 'Returning Series' : 'Released', networks: def.kind === 'show' ? ['Mock Network'] : [], studios: ['Mock Studios'], originalLanguage: 'en', spokenLanguages: ['en'], countries: ['US'], imdbId: 'tt0000001', tmdbId: 1 },
    ratings: hasRatings ? { imdb: 8.1, imdbVotes: 640000, rottenTomatoes: 92, metacritic: 81 } : undefined,
    collection: def.id === 'blade-runner-2049' ? { id: '3', name: 'Blade Runner Collection' } : undefined,
    moreLikeThis: more,
  };
}

export function handlePeople(method: string, path: string): Reply | null {
  const m = /^\/people\/([^/]+)$/.exec(path);
  if (method !== 'GET' || !m) return null;
  const p = PEOPLE.find((x) => x.id === m[1]);
  if (!p) return { status: 404, body: { error: { code: 'not_found', message: 'no such person' } } };
  const inLibrary: FilmographyItem[] = byRole(p).flatMap(({ id, role }) => {
    const def = db.find(id);
    if (!def) return [];
    return [{ tmdbId: null, kind: def.kind, title: def.title, year: def.year, poster: null, department: role, character: role === 'cast' ? 'Lead role' : null, job: role === 'crew' ? 'Director' : null, titleId: def.id, card: db.cardOf(def) } as FilmographyItem];
  });
  const body: PersonDetail = {
    id: p.id,
    tmdbId: 1000 + Number(p.id),
    name: p.name,
    photo: null,
    biography: p.bio,
    birthday: p.born,
    deathday: p.died ?? null,
    placeOfBirth: p.place,
    knownForDepartment: p.dept,
    knownFor: inLibrary.slice(0, 3).map((i) => ({ tmdbId: 1, kind: i.kind, title: i.title, year: i.year, poster: null, titleId: i.titleId })),
    filmography: { inLibrary, notInLibrary: NOT_IN_LIBRARY },
  };
  return { status: 200, body };
}
