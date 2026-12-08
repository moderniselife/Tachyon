import { keepPreviousData, useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { EpisodeCard, HomeData, Library, LibraryFilter, LibrarySort, ServerStatus, TitleCard, TitleDetail } from './types';

export const keys = {
  home: ['home'] as const,
  libraries: ['libraries'] as const,
  status: ['status'] as const,
  title: (id: string) => ['title', id] as const,
  children: (id: string) => ['children', id] as const,
  search: (q: string) => ['search', q] as const,
  titles: (id: string, filter: string, sort: string) => ['titles', id, filter, sort] as const,
};

export const useHome = () => useQuery({ queryKey: keys.home, queryFn: ({ signal }) => api.get<HomeData>('/home', undefined, signal) });
export const useLibraries = () => useQuery({ queryKey: keys.libraries, queryFn: ({ signal }) => api.get<Library[]>('/libraries', undefined, signal), staleTime: 60_000 });
export const useStatus = () => useQuery({ queryKey: keys.status, queryFn: ({ signal }) => api.get<ServerStatus>('/status', undefined, signal), staleTime: 30_000 });
export const useTitle = (id: string) => useQuery({ queryKey: keys.title(id), queryFn: ({ signal }) => api.get<TitleDetail>(`/titles/${id}`, undefined, signal) });

export function useChildren<T extends TitleCard = EpisodeCard>(id: string | undefined) {
  return useQuery({
    queryKey: keys.children(id ?? ''),
    queryFn: ({ signal }) => api.get<T[]>(`/titles/${id}/children`, undefined, signal),
    enabled: !!id,
  });
}

export function useSearch(q: string) {
  return useQuery({
    queryKey: keys.search(q),
    queryFn: ({ signal }) => api.get<{ items: TitleCard[] }>('/search', { q }, signal),
    enabled: q.trim().length > 0,
    placeholderData: keepPreviousData,
  });
}

export function useLibraryTitles(id: string, filter: LibraryFilter, sort: LibrarySort) {
  return useInfiniteQuery({
    queryKey: keys.titles(id, filter, sort),
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }) =>
      api.page<TitleCard>(`/libraries/${id}/titles`, { cursor: pageParam, limit: 60, params: { filter, sort }, signal }),
    getNextPageParam: (last) => last.nextCursor,
  });
}

export function useMarkWatched(id: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (watched: boolean) => (watched ? api.post(`/titles/${id}/watched`) : api.del(`/titles/${id}/watched`)),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['title'] });
      void qc.invalidateQueries({ queryKey: ['children'] });
      void qc.invalidateQueries({ queryKey: keys.home });
    },
  });
}
