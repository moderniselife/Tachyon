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

export interface DiscoverPage {
  pick: DiscoverPick | null;
  genres: GenreOption[];
  rows: DiscoverRow[];
  /** False while there is nothing to go on yet and the page is a shuffle. */
  personalised: boolean;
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
