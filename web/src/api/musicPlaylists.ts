import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { MusicPlaylistCard, MusicPlaylistDetail } from './types';

const keys = {
  all: ['music', 'playlists'] as const,
  one: (id: string) => ['music', 'playlists', id] as const,
};

export const useMusicPlaylists = () => useQuery({ queryKey: keys.all, queryFn: ({ signal }) => api.get<{ items: MusicPlaylistCard[] }>('/music/playlists', undefined, signal) });
export const useMusicPlaylist = (id: string) => useQuery({ queryKey: keys.one(id), queryFn: ({ signal }) => api.get<MusicPlaylistDetail>(`/music/playlists/${id}`, undefined, signal), refetchInterval: (q) => ((q.state.data?.waiting ?? 0) > 0 ? 5000 : false) });

function useInvalidate() {
  const qc = useQueryClient();
  return (d?: MusicPlaylistDetail) => {
    if (d) qc.setQueryData(keys.one(d.id), d);
    void qc.invalidateQueries({ queryKey: keys.all, exact: true });
  };
}

export function useCreateMusicPlaylist() {
  const done = useInvalidate();
  return useMutation({ mutationFn: (b: { name: string; trackIds?: string[] }) => api.post<MusicPlaylistDetail>('/music/playlists', b), onSuccess: done });
}
export function useAddToMusicPlaylist() {
  const done = useInvalidate();
  return useMutation({ mutationFn: ({ id, trackIds }: { id: string; trackIds: string[] }) => api.post<MusicPlaylistDetail>(`/music/playlists/${id}/tracks`, { trackIds }), onSuccess: done });
}
export function useRemoveFromMusicPlaylist() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, itemId }: { id: string; itemId: string }) => api.del(`/music/playlists/${id}/tracks/${itemId}`),
    onSuccess: (_, v) => void qc.invalidateQueries({ queryKey: ['music', 'playlists'] }).then(() => qc.invalidateQueries({ queryKey: keys.one(v.id) })),
  });
}
export function useReorderMusicPlaylist() {
  const done = useInvalidate();
  return useMutation({ mutationFn: ({ id, itemIds }: { id: string; itemIds: string[] }) => api.put<MusicPlaylistDetail>(`/music/playlists/${id}/order`, { itemIds }), onSuccess: done });
}
export function useRenameMusicPlaylist() {
  const done = useInvalidate();
  return useMutation({ mutationFn: ({ id, name }: { id: string; name: string }) => api.patch<MusicPlaylistDetail>(`/music/playlists/${id}`, { name }), onSuccess: done });
}
export function useDeleteMusicPlaylist() {
  const qc = useQueryClient();
  return useMutation({ mutationFn: (id: string) => api.del(`/music/playlists/${id}`), onSuccess: () => void qc.invalidateQueries({ queryKey: keys.all }) });
}

/** The order after moving entry `from` to `to` (both indexes into `ids`). */
export function moved<T>(ids: T[], from: number, to: number): T[] {
  if (from === to || from < 0 || to < 0 || from >= ids.length || to >= ids.length) return ids;
  const next = ids.slice();
  const [x] = next.splice(from, 1);
  next.splice(to, 0, x);
  return next;
}
