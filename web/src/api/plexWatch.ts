import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export interface PlexApplied {
  read?: number;
  watched?: number;
  inProgress?: number;
  already?: number;
  notInLibrary?: number;
  pending?: number;
}

export interface PlexServerReport extends PlexApplied {
  name: string;
  owned: boolean;
  reachable: boolean;
  error?: string;
}

export interface PlexSync {
  oldDatabase?: PlexApplied;
  history?: PlexApplied;
  servers?: PlexServerReport[];
  sent?: number;
  error?: string;
}

export interface PlexOldDatabase {
  name: string;
  watched: number;
  inProgress: number;
  appliedAt?: string | null;
  applied?: (PlexApplied & { error?: string }) | null;
}

export interface PlexWatchStatus {
  linked: boolean;
  username?: string | null;
  sendToPlex?: boolean;
  sendEarlier?: boolean;
  syncing?: boolean;
  lastSyncAt?: string | null;
  lastSync?: PlexSync | null;
  error?: string | null;
  oldDatabase?: PlexOldDatabase | null;
  datesWaiting?: number;
}

export interface PlexLinkStart {
  url: string;
  code: string;
  linkUrl: string;
  expiresIn: number;
}

export type PlexPoll = 'pending' | 'linked' | 'expired';

export const PLEX_WATCH_KEY = ['plex-watch', 'status'] as const;

/** Polls every 2 seconds while a sync runs. */
export const usePlexWatchStatus = (enabled = true) =>
  useQuery({
    queryKey: PLEX_WATCH_KEY,
    queryFn: ({ signal }) => api.get<PlexWatchStatus>('/plex-watch/status', undefined, signal),
    refetchInterval: (q) => (q.state.data?.syncing ? 2000 : false),
    enabled,
  });

export function usePlexWatchActions() {
  const qc = useQueryClient();
  const refresh = () => void qc.invalidateQueries({ queryKey: PLEX_WATCH_KEY });
  return {
    start: useMutation({ mutationFn: (short: boolean) => api.post<PlexLinkStart>(`/plex-watch/link/start${short ? '?short=1' : ''}`) }),
    poll: useMutation({ mutationFn: () => api.post<{ status: PlexPoll; username?: string }>('/plex-watch/link/poll'), onSuccess: refresh }),
    unlink: useMutation({ mutationFn: () => api.del('/plex-watch/link'), onSuccess: refresh }),
    sync: useMutation({ mutationFn: () => api.post<{ started: boolean }>('/plex-watch/sync'), onSuccess: refresh }),
    prefs: useMutation({ mutationFn: (b: { sendToPlex?: boolean; sendEarlier?: boolean }) => api.put<PlexWatchStatus>('/plex-watch/prefs', b), onSuccess: refresh }),
  };
}

const n = (v: number | undefined, one: string, many: string) => `${v ?? 0} ${v === 1 ? one : many}`;

/** One line for what a sync brought in, e.g. "12 watched, 2 in progress from Plex · 1 sent to Plex". */
export function describePlexSync(s: PlexSync | null | undefined): string {
  if (!s) return 'Not synced yet.';
  if (s.error) return `Failed: ${s.error}`;
  const all = [s.oldDatabase, s.history, ...(s.servers ?? [])].filter((x): x is PlexApplied => !!x);
  const watched = all.reduce((a, x) => a + (x.watched ?? 0), 0);
  const progress = all.reduce((a, x) => a + (x.inProgress ?? 0), 0);
  const pending = all.reduce((a, x) => a + (x.pending ?? 0), 0);
  const parts = [`${n(watched, 'title', 'titles')} marked watched${progress ? `, ${progress} in progress` : ''} from Plex`];
  parts.push(s.sent ? `${n(s.sent, 'title', 'titles')} sent to Plex` : 'nothing new to send');
  if (pending) parts.push(`${pending} still being looked up`);
  return parts.join(' · ');
}
