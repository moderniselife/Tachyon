import { keepPreviousData, useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { CollectionSummary, EpisodeCard, HomeData, Library, LibraryFilter, LibrarySort, Marks, Page, PlayQueue, PlaylistDetail, PersonDetail, PlaylistSummary, ServerStatus, TitleCard, TitleDetail } from './types';

export const keys = {
  home: ['home'] as const,
  libraries: ['libraries'] as const,
  status: ['status'] as const,
  title: (id: string) => ['title', id] as const,
  children: (id: string) => ['children', id] as const,
  search: (q: string, categories: string, match: string) => ['search', q, categories, match] as const,
  titles: (id: string, filter: string, sort: string, categories: string, match: string) => ['titles', id, filter, sort, categories, match] as const,
};

export const useHome = () => useQuery({ queryKey: keys.home, queryFn: ({ signal }) => api.get<HomeData>('/home', undefined, signal), refetchOnMount: 'always' });
export const useLibraries = () => useQuery({ queryKey: keys.libraries, queryFn: ({ signal }) => api.get<Library[]>('/libraries', undefined, signal), staleTime: 60_000 });
export const useStatus = () => useQuery({ queryKey: keys.status, queryFn: ({ signal }) => api.get<ServerStatus>('/status', undefined, signal), staleTime: 30_000 });
export const useTitle = (id: string) => useQuery({ queryKey: keys.title(id), queryFn: ({ signal }) => api.get<TitleDetail>(`/titles/${id}`, undefined, signal) });

export const usePerson = (id: string) => useQuery({ queryKey: ['person', id], queryFn: ({ signal }) => api.get<PersonDetail>(`/people/${id}`, undefined, signal) });

export function useChildren<T extends TitleCard = EpisodeCard>(id: string | undefined) {
  return useQuery({
    queryKey: keys.children(id ?? ''),
    queryFn: ({ signal }) => api.get<T[]>(`/titles/${id}/children`, undefined, signal),
    enabled: !!id,
  });
}

/** `categories`: category ids; titles in all of them, or in any when `match` is 'any' (Search's pills). */
export function useSearch(q: string, categories: string[] = [], match: 'all' | 'any' = 'all') {
  const cats = categories.join(',');
  return useQuery({
    queryKey: keys.search(q, cats, match),
    queryFn: ({ signal }) => api.get<{ items: TitleCard[]; hidden?: TitleCard[] }>('/search', { q, categories: cats || undefined, match: cats && match === 'any' ? 'any' : undefined }, signal),
    enabled: q.trim().length > 0,
    placeholderData: keepPreviousData,
  });
}

export function useLibraryTitles(id: string, filter: LibraryFilter, sort: LibrarySort, categories: string[] = [], match: 'all' | 'any' = 'all') {
  const cats = categories.join(',');
  return useInfiniteQuery({
    queryKey: keys.titles(id, filter, sort, cats, match),
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }) =>
      api.page<TitleCard>(`/libraries/${id}/titles`, { cursor: pageParam, limit: 60, params: { filter, sort, categories: cats || undefined, match: cats && match === 'any' ? 'any' : undefined }, signal }),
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

// ---- collections, watchlist, playlists ----

export const useCollections = (opts: { q?: string; sort?: 'titles' | 'name'; all?: boolean } = {}) =>
  useQuery({
    queryKey: ['collections', opts.q ?? '', opts.sort ?? 'titles', !!opts.all],
    queryFn: ({ signal }) => api.get<CollectionSummary[]>('/collections', { q: opts.q || undefined, sort: opts.sort, all: opts.all ? 1 : undefined }, signal),
    staleTime: 30_000,
    placeholderData: (prev) => prev,
  });
export const useCollection = (id: string) => useQuery({ queryKey: ['collection', id], queryFn: ({ signal }) => api.get<CollectionSummary>(`/collections/${id}`, undefined, signal) });
export function useCollectionTitles(id: string) {
  return useInfiniteQuery({
    queryKey: ['collection-titles', id],
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }) => api.page<TitleCard>(`/collections/${id}/titles`, { cursor: pageParam, limit: 60, signal }),
    getNextPageParam: (last: Page<TitleCard>) => last.nextCursor,
  });
}

export const useMarks = () => useQuery({ queryKey: ['marks'], queryFn: ({ signal }) => api.get<Marks>('/marks', undefined, signal), staleTime: 30_000 });
/** Everything this profile has hearted, newest first. */
export const useFavorites = () => useQuery({ queryKey: ['favorites'], queryFn: ({ signal }) => api.get<Page<TitleCard>>('/favorites', { limit: 200 }, signal) });
/** `kind`: only movies or only shows (My List's tabs); left out, both. */
export const useWatchlistItems = (kind?: 'movie' | 'show') =>
  useQuery({ queryKey: ['watchlist', kind ?? 'all'], queryFn: ({ signal }) => api.get<Page<TitleCard>>('/watchlist', { limit: 200, kind }, signal) });

function invalidateMarks(qc: ReturnType<typeof useQueryClient>) {
  for (const k of ['marks', 'watchlist', 'title', 'home', 'favorites']) void qc.invalidateQueries({ queryKey: [k] });
}

/** Add to or remove from the watchlist. */
export function useToggleWatchlist() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, on }: { id: string; on: boolean }) => (on ? api.put(`/titles/${id}/watchlist`, {}) : api.del(`/titles/${id}/watchlist`)),
    onSuccess: () => invalidateMarks(qc),
  });
}

export function useToggleFavorite() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, on }: { id: string; on: boolean }) => (on ? api.put(`/titles/${id}/favorite`, {}) : api.del(`/titles/${id}/favorite`)),
    onSuccess: () => invalidateMarks(qc),
  });
}

export function useRate() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, rating }: { id: string; rating: number | null }) => (rating ? api.put(`/titles/${id}/rating`, { rating }) : api.del(`/titles/${id}/rating`)),
    onSuccess: () => invalidateMarks(qc),
  });
}

export const usePlaylists = () => useQuery({ queryKey: ['playlists'], queryFn: ({ signal }) => api.get<PlaylistSummary[]>('/playlists', undefined, signal) });
export const usePlaylist = (id: string) => useQuery({ queryKey: ['playlist', id], queryFn: ({ signal }) => api.get<PlaylistDetail>(`/playlists/${id}`, undefined, signal) });

export function usePlaylistActions() {
  const qc = useQueryClient();
  const done = () => {
    void qc.invalidateQueries({ queryKey: ['playlists'] });
    void qc.invalidateQueries({ queryKey: ['playlist'] });
  };
  return {
    create: useMutation({ mutationFn: (b: { name: string; titleIds?: string[] }) => api.post<PlaylistDetail>('/playlists', b), onSuccess: done }),
    rename: useMutation({ mutationFn: ({ id, name }: { id: string; name: string }) => api.patch<PlaylistDetail>(`/playlists/${id}`, { name }), onSuccess: done }),
    remove: useMutation({ mutationFn: (id: string) => api.del(`/playlists/${id}`), onSuccess: done }),
    add: useMutation({ mutationFn: ({ id, titleIds }: { id: string; titleIds: string[] }) => api.post<PlaylistDetail>(`/playlists/${id}/items`, { titleIds }), onSuccess: done }),
    removeItem: useMutation({ mutationFn: ({ id, itemId }: { id: string; itemId: string }) => api.del(`/playlists/${id}/items/${itemId}`), onSuccess: done }),
    reorder: useMutation({ mutationFn: ({ id, itemIds }: { id: string; itemIds: string[] }) => api.put<PlaylistDetail>(`/playlists/${id}/order`, { itemIds }), onSuccess: done }),
  };
}

/** Make a server-side queue ("play all" / "shuffle"). */
export const createQueue = (body: { playlistId?: string; collectionId?: string; titleId?: string; titleIds?: string[]; shuffle?: boolean; startTitleId?: string; startItemId?: string }) =>
  api.post<PlayQueue>('/queues', body);
