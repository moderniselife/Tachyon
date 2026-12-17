import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export interface ImportResult {
  source: string;
  rows: number;
  titles: number;
  matched: number;
  notFound: number;
  inLibrary: number;
  markedWatched: number;
  at: string;
}

export interface ImportSource {
  source: string;
  titles: number;
  lastWatched?: string | null;
}

export interface HistoryImports {
  running: boolean;
  source?: string;
  done?: number;
  total?: number;
  last?: ImportResult;
  error?: string;
  sources: ImportSource[];
}

export interface ImportUpload {
  source: 'netflix' | 'csv';
  text: string;
  profileName?: string;
  /** "add" (the server's default) keeps what that service already imported; "replace" forgets it first. */
  mode?: 'add' | 'replace';
}

const KEY = ['history', 'imports'] as const;

/** Watch history brought in from other services; polls every 1.5 seconds while matching. */
export const useHistoryImports = () =>
  useQuery({
    queryKey: KEY,
    queryFn: ({ signal }) => api.get<HistoryImports>('/history/imports', undefined, signal),
    refetchInterval: (q) => (q.state.data?.running ? 1500 : false),
  });

export function useHistoryImportActions() {
  const qc = useQueryClient();
  const refresh = () => void qc.invalidateQueries({ queryKey: KEY });
  return {
    start: useMutation({
      mutationFn: (b: ImportUpload) => api.post<{ started: boolean; rows: number; titles: number }>('/history/imports', b),
      onSuccess: refresh,
    }),
    forget: useMutation({ mutationFn: (source: string) => api.del(`/history/imports/${encodeURIComponent(source)}`), onSuccess: refresh }),
  };
}

/** "Netflix", "Trakt", "A CSV file". */
export function sourceName(source: string): string {
  if (source === 'netflix') return 'Netflix';
  if (source === 'trakt') return 'Trakt';
  return 'A CSV file';
}

const n = (k: number, one: string, many: string) => `${k} ${k === 1 ? one : many}`;

/** One line for a finished import, e.g. "Found 212 of 240 titles. 31 are on this server; 40 marked watched." */
export function describeImport(r: ImportResult): string {
  const found = `Found ${r.notFound === 0 ? n(r.titles, 'title', 'titles') : `${r.titles - r.notFound} of ${n(r.titles, 'title', 'titles')}`}.`;
  if (r.inLibrary === 0) return `${found} None are on this server yet; they shape what Search suggests you request.`;
  const here = `${r.inLibrary} ${r.inLibrary === 1 ? 'is' : 'are'} on this server`;
  return r.markedWatched > 0 ? `${found} ${here}; ${n(r.markedWatched, 'film or episode', 'films and episodes')} marked watched.` : `${found} ${here}.`;
}
