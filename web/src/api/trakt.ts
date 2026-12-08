import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export interface TraktSync {
  importedMovies?: number;
  importedEpisodes?: number;
  exportedMovies?: number;
  exportedEpisodes?: number;
  watchlistAdded?: number;
  notInLibrary?: number;
  skipped?: number;
  error?: string;
}

export interface TraktStatus {
  configured: boolean;
  linked: boolean;
  username?: string | null;
  scrobble?: boolean;
  syncWatchlist?: boolean;
  syncing?: boolean;
  lastSyncAt?: string | null;
  lastSync?: TraktSync | null;
  error?: string | null;
}

export interface TraktLinkStart {
  userCode: string;
  verificationUrl: string;
  expiresIn: number;
  interval: number;
}

export type TraktPoll = 'pending' | 'slow_down' | 'linked' | 'expired' | 'denied';

const KEY = ['trakt', 'status'] as const;

/** Polls every 2 seconds while a sync runs. */
export const useTraktStatus = () =>
  useQuery({
    queryKey: KEY,
    queryFn: ({ signal }) => api.get<TraktStatus>('/trakt/status', undefined, signal),
    refetchInterval: (q) => (q.state.data?.syncing ? 2000 : false),
  });

export function useTraktActions() {
  const qc = useQueryClient();
  const refresh = () => void qc.invalidateQueries({ queryKey: KEY });
  return {
    start: useMutation({ mutationFn: () => api.post<TraktLinkStart>('/trakt/link/start') }),
    poll: useMutation({ mutationFn: () => api.post<{ status: TraktPoll }>('/trakt/link/poll'), onSuccess: refresh }),
    unlink: useMutation({ mutationFn: () => api.del('/trakt/link'), onSuccess: refresh }),
    sync: useMutation({ mutationFn: () => api.post<{ started: boolean }>('/trakt/sync'), onSuccess: refresh }),
    prefs: useMutation({ mutationFn: (b: { scrobble?: boolean; syncWatchlist?: boolean }) => api.put<TraktStatus>('/trakt/prefs', b), onSuccess: refresh }),
  };
}

/** One line for a sync result, e.g. "Imported 3 films and 12 episodes · sent 1 film". */
export function describeSync(s: TraktSync | null | undefined): string {
  if (!s) return 'Not synced yet.';
  if (s.error) return `Failed: ${s.error}`;
  const n = (v: number | undefined, one: string, many: string) => `${v ?? 0} ${v === 1 ? one : many}`;
  const parts = [`Imported ${n(s.importedMovies, 'film', 'films')} and ${n(s.importedEpisodes, 'episode', 'episodes')}`];
  const sent = (s.exportedMovies ?? 0) + (s.exportedEpisodes ?? 0);
  parts.push(sent > 0 ? `sent ${n(s.exportedMovies, 'film', 'films')} and ${n(s.exportedEpisodes, 'episode', 'episodes')}` : 'nothing to send');
  if (s.watchlistAdded) parts.push(`${n(s.watchlistAdded, 'watchlist title', 'watchlist titles')} added`);
  return parts.join(' · ');
}
