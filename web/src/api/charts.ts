import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

/** One place in a chart: in the library (titleId) or not (request it). */
export interface ChartItem {
  rank: number;
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  overview: string | null;
  poster: string | null;
  backdrop: string | null;
  titleId: string | null;
  season?: string;
  /** Not here but requested: by this account (`mine`) or someone else (`others`). */
  requested?: 'mine' | 'others';
  /** On this profile's list, waiting for it to arrive. */
  wanted?: boolean;
}

/** Something on the profile's list that the library doesn't have yet. */
export interface WantedItem {
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  poster: string | null;
  createdAt: string;
}

export interface Chart {
  id: string;
  name: string;
  service: string | null;
  /** official: the service's own Top 10; top10: a daily Top 10 (MDBList); popular: TMDB popularity there; custom: an admin's list. */
  kind: 'official' | 'top10' | 'popular' | 'custom';
  week: string | null;
  items: ChartItem[];
  /** Titles like the #1 that the library already has. */
  related?: ChartItem[];
}

export interface ChartsResponse {
  charts: Chart[];
  region: string;
  regions?: { code: string; name: string }[];
  building: boolean;
}

export const useCharts = (enabled = true, region?: string) =>
  useQuery({
    queryKey: ['charts', region ?? ''],
    queryFn: ({ signal }) => api.get<ChartsResponse>('/charts', region ? { region } : undefined, signal),
    enabled,
    staleTime: 10 * 60_000,
    // the first build after a restart takes a minute
    refetchInterval: (q) => (q.state.data && q.state.data.charts.length === 0 && q.state.data.building ? 15_000 : false),
  });

export const chartTrailer = (it: Pick<ChartItem, 'mediaType' | 'tmdbId'>) => api.get<{ key: string }>(`/charts/trailer/${it.mediaType}/${it.tmdbId}`);

export const useWanted = (enabled = true) =>
  useQuery({ queryKey: ['wanted'], queryFn: ({ signal }) => api.get<{ items: WantedItem[] }>('/wanted', undefined, signal), enabled });

/** Puts a title on (or takes it off) the profile's list. Not here yet: Tachyon tells you when it arrives. */
export function useSetWanted() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ item, on }: { item: Pick<ChartItem, 'mediaType' | 'tmdbId' | 'title' | 'year' | 'poster'>; on: boolean }) =>
      on
        ? api.put<{ wanted?: boolean; titleId?: string }>(`/wanted/${item.mediaType}/${item.tmdbId}`, { title: item.title, year: item.year, poster: item.poster })
        : api.del(`/wanted/${item.mediaType}/${item.tmdbId}`).then(() => ({})),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['wanted'] });
      void qc.invalidateQueries({ queryKey: ['charts'] });
      void qc.invalidateQueries({ queryKey: ['watchlist'] });
      // a title already here goes on My List, which is a Home row
      void qc.invalidateQueries({ queryKey: ['home'] });
    },
  });
}
