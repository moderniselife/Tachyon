import { useQuery } from '@tanstack/react-query';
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

export const chartTrailer = (it: ChartItem) => api.get<{ key: string }>(`/charts/trailer/${it.mediaType}/${it.tmdbId}`);
