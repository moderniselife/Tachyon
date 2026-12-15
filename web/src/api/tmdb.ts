import { useQuery } from '@tanstack/react-query';
import { api } from './client';
import type { TitleFacts, Trailer } from './types';

export interface TmdbPerson {
  personId: null;
  name: string;
  photo: string | null;
  character?: string | null;
  job?: string | null;
}

export interface TmdbSeason {
  number: number;
  name: string | null;
  overview?: string | null;
  airDate: string | null;
  episodeCount: number;
  poster?: string | null;
}

export interface TmdbRelated {
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  poster: string | null;
  titleId: string | null;
}

/** `GET /tmdb/{movie|tv}/{id}`: a title the library may not have, straight from TMDB. */
export interface TmdbTitle {
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  /** Set when the library has it and this account can open it. */
  titleId: string | null;
  title: string;
  originalTitle?: string | null;
  year: number | null;
  overview: string | null;
  genres: string[];
  runtimeMs: number | null;
  firstAired: string | null;
  lastAired: string | null;
  seasonCount: number | null;
  episodeCount: number | null;
  /** TMDB, 0..10. */
  rating: number | null;
  ratings?: { tmdb?: number | null };
  certifications?: Record<string, string>;
  keywords?: string[];
  poster: string | null;
  backdrop: string | null;
  logo?: string | null;
  cast: TmdbPerson[];
  crew: TmdbPerson[];
  trailers: Trailer[];
  facts?: TitleFacts;
  seasons: TmdbSeason[];
  moreLikeThis: TmdbRelated[];
}

export const useTmdbTitle = (mediaType: string | undefined, tmdbId: string | undefined) =>
  useQuery({
    queryKey: ['tmdb', mediaType ?? '', tmdbId ?? ''] as const,
    queryFn: ({ signal }) => api.get<TmdbTitle>(`/tmdb/${mediaType}/${tmdbId}`, undefined, signal),
    enabled: (mediaType === 'movie' || mediaType === 'tv') && !!tmdbId && /^\d+$/.test(tmdbId),
    staleTime: 5 * 60_000,
    retry: false,
  });

/** Where a not-in-the-library title lives in the app. */
export const tmdbHref = (mediaType: 'movie' | 'tv', tmdbId: number) => `/tmdb/${mediaType}/${tmdbId}`;
