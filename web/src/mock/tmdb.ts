// Mock TMDB pages: a title the library doesn't have, for the full not-in-the-library page.
import { mockCharts } from './charts';

const json = (body: unknown, status = 200) => ({ body, status });

/** The chart entry (or a stand-in) for a TMDB id, so the page matches what was tapped. */
function lookup(mediaType: 'movie' | 'tv', tmdbId: number) {
  const regions = ['AU', 'NZ', 'US', 'GB'];
  for (const r of regions) {
    for (const c of mockCharts(r).charts) {
      const hit = [...c.items, ...(c.related ?? [])].find((i) => i.tmdbId === tmdbId && i.mediaType === mediaType);
      if (hit) return hit;
    }
  }
  return null;
}

export function handleTmdb(method: string, path: string): { body: unknown; status: number } | null {
  const m = /^\/tmdb\/(movie|tv)\/(\d+)$/.exec(path);
  if (method !== 'GET' || !m) return null;
  const mediaType = m[1] as 'movie' | 'tv';
  const tmdbId = Number(m[2]);
  const hit = lookup(mediaType, tmdbId);
  const show = mediaType === 'tv';
  const slug = hit?.poster?.match(/mock-art\/(.+)-poster/)?.[1] ?? 'sintel';
  const title = hit?.title ?? `Title ${tmdbId}`;
  const person = (name: string, character: string | null, job: string | null) => ({ personId: null, name, photo: null, character, job });
  return json({
    mediaType,
    tmdbId,
    titleId: hit?.titleId ?? null,
    title,
    year: hit?.year ?? 2024,
    overview: hit?.overview ?? 'A story from TMDB that this library does not have yet.',
    genres: ['Drama', 'Mystery'],
    runtimeMs: show ? null : 98 * 60_000,
    firstAired: '2024-03-01',
    lastAired: show ? '2024-05-10' : null,
    seasonCount: show ? 3 : null,
    episodeCount: show ? 24 : null,
    rating: 7.8,
    ratings: { tmdb: 7.8 },
    certifications: { US: show ? 'TV-MA' : 'PG-13', AU: show ? 'MA15+' : 'M' },
    keywords: ['open movie', 'mystery'],
    poster: `/mock-art/${slug}-poster.webp`,
    backdrop: `/mock-art/${slug}-backdrop.webp`,
    cast: [person('Alex Rivera', 'The lead', null), person('Sam Okafor', 'The friend', null)],
    crew: [person('Jo Marlowe', null, show ? 'Creator' : 'Director')],
    trailers: [{ key: 'aqz-KE-bpKQ', name: 'Official Trailer', type: 'Trailer' }],
    facts: {
      tagline: 'Some stories take their time.',
      status: show ? 'Returning Series' : 'Released',
      networks: show ? ['Mock Network'] : [],
      studios: ['Mock Studios'],
      originalLanguage: 'en',
      spokenLanguages: ['en', 'fr'],
      countries: ['US', 'GB'],
      imdbId: 'tt0000001',
      tmdbId,
    },
    seasons: show ? [1, 2, 3].map((n) => ({ number: n, name: `Season ${n}`, overview: n === 1 ? 'It begins.' : null, airDate: `${2023 + n}-01-15`, episodeCount: 8, poster: `/mock-art/${slug}-poster.webp` })) : [],
    moreLikeThis: [1000, 1001, 1002, 1003].filter((id) => id !== tmdbId).map((id) => {
      const r = lookup('movie', id) ?? lookup('tv', id);
      return { mediaType: r?.mediaType ?? 'movie', tmdbId: id, title: r?.title ?? `Title ${id}`, year: r?.year ?? 2024, poster: r?.poster ?? null, titleId: r?.titleId ?? null };
    }),
  });
}
