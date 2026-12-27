import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { TitleCard } from './types';

/** A genre bucket to pick in onboarding, or a chip on Discover. */
export interface GenreOption {
  id: string;
  name: string;
  /** A backdrop from a well-liked title in it. */
  art: string | null;
}

export interface GenrePicks {
  love: string[];
  avoid: string[];
}

/** What this profile told us it loves (asked once per profile, on whichever device opens first). */
export interface Taste {
  needsOnboarding: boolean;
  onboarded: boolean;
  skipped: boolean;
  genres: GenrePicks;
  /** Hearted shows and movies. */
  titles: TitleCard[];
}

export interface TasteUpdate {
  genres?: GenrePicks;
  /** The whole set of loved titles (replaces the hearted shows and movies). */
  titles?: string[];
  done?: boolean;
  skip?: boolean;
}

export interface DiscoverItem extends TitleCard {
  /** Why it's here ("Because you liked Severance"). */
  reason?: string | null;
}

export interface DiscoverPick extends DiscoverItem {
  reason: string;
  overview: string | null;
  logo?: string | null;
}

export interface DiscoverRow {
  id: string;
  title: string;
  subtitle?: string | null;
  style: 'poster' | 'landscape';
  items: DiscoverItem[];
}

/** A film or show the server doesn't have, suggested to request (opens its TMDB page). */
export interface RequestSuggestion {
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  poster: string | null;
  /** Someone here has already asked for it. */
  requested: boolean;
}

/** A row of titles to request, placed after the first `after` library rows. */
export interface RequestRow {
  id: string;
  title: string;
  subtitle: string;
  after: number;
  items: RequestSuggestion[];
}

export interface DiscoverPage {
  pick: DiscoverPick | null;
  genres: GenreOption[];
  rows: DiscoverRow[];
  /** False while there is nothing to go on yet and the page is a shuffle. */
  personalised: boolean;
  /** Search only: films and shows not on the server, to request (absent from older servers). */
  requestRows?: RequestRow[];
}

/** Library rows with the request rows placed among them. */
export function withRequestRows(page: Pick<DiscoverPage, 'rows' | 'requestRows'>): ({ kind: 'library'; row: DiscoverRow } | { kind: 'request'; row: RequestRow })[] {
  const req = page.requestRows ?? [];
  const out: ({ kind: 'library'; row: DiscoverRow } | { kind: 'request'; row: RequestRow })[] = [];
  const place = (n: number) => req.filter((r) => r.after === n).forEach((row) => out.push({ kind: 'request', row }));
  place(0);
  page.rows.forEach((row, i) => {
    out.push({ kind: 'library', row });
    place(i + 1);
  });
  req.filter((r) => r.after > page.rows.length).forEach((row) => out.push({ kind: 'request', row }));
  return out;
}

export const tasteKey = ['taste'] as const;

export const useTaste = (enabled = true) =>
  useQuery({ queryKey: tasteKey, queryFn: ({ signal }) => api.get<Taste>('/taste', undefined, signal), staleTime: 5 * 60_000, enabled });

export const useTasteGenres = () =>
  useQuery({ queryKey: ['taste', 'genres'], queryFn: ({ signal }) => api.get<GenreOption[]>('/taste/genres', undefined, signal), staleTime: 10 * 60_000 });

export function useTasteCandidates(kind: 'show' | 'movie', q: string) {
  return useQuery({
    queryKey: ['taste', 'titles', kind, q],
    queryFn: ({ signal }) => api.get<{ items: TitleCard[] }>('/taste/titles', q ? { kind, q } : { kind }, signal),
    staleTime: 5 * 60_000,
  });
}

export function useSaveTaste() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (u: TasteUpdate) => api.put<Taste>('/taste', u),
    onSuccess: (t) => {
      qc.setQueryData(tasteKey, t);
      qc.invalidateQueries({ queryKey: ['discover'] });
      qc.invalidateQueries({ queryKey: ['marks'] });
    },
  });
}

export function useDiscover(pick: number, genre: string | null) {
  const params: Record<string, string> = {};
  if (pick > 0) params.pick = String(pick);
  if (genre) params.genre = genre;
  return useQuery({
    queryKey: ['discover', pick, genre],
    queryFn: ({ signal }) => api.get<DiscoverPage>('/discover', params, signal),
    staleTime: 2 * 60_000,
  });
}

export function useNotInterested() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => api.post(`/titles/${id}/not-interested`, {}),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['discover'] }),
  });
}

/** A Discover card was opened: a signal for what Discover shows next. */
export function recordOpen(id: string) {
  api.post('/taste/events', { titleId: id, kind: 'open', source: 'discover' }).catch(() => {});
}

/** One title to ask about on "Tune your recommendations". */
export interface TuneCard extends TitleCard {
  overview?: string | null;
  runtimeMin?: number | null;
  rating?: number | null;
  /** YouTube video id of its trailer. */
  trailerKey?: string | null;
}

export type TuneAnswer = 'love' | 'like' | 'dislike' | 'unseen' | 'skip';

export const fetchTuneNext = () => api.get<{ items: TuneCard[] }>('/taste/next', { count: '10' });
export const rateTitle = (titleId: string, rating: TuneAnswer) => api.post('/taste/rate', { titleId, rating });
export const tunePromptAction = (action: 'shown' | 'never') => api.post('/taste/prompt', { action });

/** Whether Home should offer the rating card; asked once a session, so it stays put once shown. */
export const useTunePrompt = () =>
  useQuery({ queryKey: ['tune', 'prompt'], queryFn: ({ signal }) => api.get<{ show: boolean }>('/taste/prompt', undefined, signal), staleTime: Infinity, gcTime: Infinity, retry: false });
