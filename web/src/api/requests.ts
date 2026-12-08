import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export interface RequestsStatus {
  enabled: boolean;
  canRequest: boolean;
}

export type SeerrStatus = 'none' | 'pending' | 'processing' | 'partial' | 'available';

export interface RequestHit {
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  overview: string | null;
  poster: string | null;
  status: SeerrStatus;
  titleId: string | null;
}

export interface MediaRequest {
  id: string;
  user: string;
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  poster: string | null;
  seasons: number[] | null;
  status: 'pending' | 'approved' | 'searching' | 'sent' | 'declined' | 'failed' | 'available';
  createdAt: string;
  titleId: string | null;
  /** `native` (Tachyon finds a release itself) or `seerr`. */
  backend?: 'native' | 'seerr';
  /** What happened last (the release sent, or why nothing fit). */
  detail?: string | null;
}

export const rkeys = {
  status: ['requests', 'status'] as const,
  search: (q: string) => ['requests', 'search', q] as const,
  list: (scope: string) => ['requests', 'list', scope] as const,
};

export const useRequestsStatus = () =>
  useQuery({ queryKey: rkeys.status, queryFn: ({ signal }) => api.get<RequestsStatus>('/requests/status', undefined, signal), staleTime: 60_000 });
export const useRequestSearch = (q: string, enabled: boolean) =>
  useQuery({
    queryKey: rkeys.search(q),
    queryFn: ({ signal }) => api.get<{ items: RequestHit[] }>('/requests/search', { q }, signal),
    enabled: enabled && q.trim().length > 1,
    placeholderData: keepPreviousData,
  });
export const useMyRequests = (scope: 'mine' | 'all' = 'mine') =>
  useQuery({ queryKey: rkeys.list(scope), queryFn: ({ signal }) => api.get<{ items: MediaRequest[] }>('/requests', scope === 'all' ? { scope } : undefined, signal) });

export function useCreateRequest() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { mediaType: 'movie' | 'tv'; tmdbId: number; seasons?: number[] }) => api.post<{ id: string; title: string; status: string }>('/requests', b),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests'] }),
  });
}

export function useCancelRequest() {
  const qc = useQueryClient();
  return useMutation({ mutationFn: (id: string) => api.del(`/requests/${id}`), onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests'] }) });
}

export const statusLabel: Record<string, string> = {
  none: 'Not requested',
  pending: 'Waiting for approval',
  processing: 'Downloading',
  partial: 'Partly available',
  available: 'Available',
  approved: 'Approved',
  searching: 'Searching',
  sent: 'Downloading',
  declined: 'Declined',
  failed: 'Not found yet',
};
