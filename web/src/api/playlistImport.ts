import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export type SyncMode = 'off' | 'add' | 'mirror';

export interface ImportProgress {
  total: number;
  ready: number;
  requested: number;
  queued: number;
  finding: number;
  notFound: number;
}

export interface ImportUnmatched {
  position: number;
  title: string;
  artist: string | null;
  reason: string | null;
  status: string;
}

export interface PlaylistImport {
  id: string;
  playlistId: string;
  source: string;
  url: string;
  title: string | null;
  syncMode: SyncMode;
  state: 'fetching' | 'working' | 'done' | 'failed';
  error: string | null;
  truncated: boolean;
  maxTracks: number;
  progress: ImportProgress;
  progressText: string;
  limitMessage: string | null;
  resumesAt: string | null;
  unmatched: ImportUnmatched[];
}

export interface ImportList {
  enabled: boolean;
  youtube: boolean;
  limit: { daily: number; used: number; remaining: number; resumesAt: string | null };
  imports: PlaylistImport[];
}

export const SYNC_CHOICES: { value: SyncMode; label: string; hint: string }[] = [
  { value: 'off', label: 'Don\'t keep in sync', hint: 'Import once.' },
  { value: 'add', label: 'Add new songs', hint: 'Songs added to the original playlist are added here too.' },
  { value: 'mirror', label: 'Add and remove', hint: 'The playlist always matches the original. Songs taken out there leave this playlist (your library keeps the files).' },
];

/** What an import is doing, in a few words. */
export function importStatus(i: Pick<PlaylistImport, 'state' | 'error'>): string {
  switch (i.state) {
    case 'fetching': return 'Reading the playlist…';
    case 'failed': return i.error ?? 'Couldn\'t read that playlist.';
    case 'done': return 'Finished';
    default: return 'Working on it';
  }
}

/** Is it worth asking again soon? */
export const isBusy = (i: Pick<PlaylistImport, 'state'>) => i.state === 'fetching' || i.state === 'working';

const KEY = ['music', 'imports'] as const;

export const useImports = () =>
  useQuery({
    queryKey: KEY,
    queryFn: ({ signal }) => api.get<ImportList>('/music/imports', undefined, signal),
    refetchInterval: (q) => (q.state.data?.imports.some(isBusy) ? 5000 : false),
  });

export function useStartImport() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { url: string; syncMode: SyncMode }) => api.post<PlaylistImport>('/music/imports', b),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['music', 'playlists'] }).then(() => qc.invalidateQueries({ queryKey: KEY })),
  });
}

export function useSetSyncMode() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, syncMode }: { id: string; syncMode: SyncMode }) => api.put<PlaylistImport>(`/music/imports/${id}`, { syncMode }),
    onSuccess: () => void qc.invalidateQueries({ queryKey: KEY }),
  });
}

export function useStopImport() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => api.del(`/music/imports/${id}`),
    onSuccess: () => void qc.invalidateQueries({ queryKey: KEY }),
  });
}

/** Whether the text looks like a link worth sending (the server checks it properly). */
export const looksLikePlaylistLink = (s: string) => /(^|\/\/|\.)(music\.)?(youtube\.com|youtu\.be)/i.test(s.trim()) && /list=/.test(s);
