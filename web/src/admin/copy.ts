import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api, ApiError } from '../api/client';
import type { Tone } from './format';

/** Copy to local storage (docs: "Copying to local storage"). */

export type CopyStatus = 'queued' | 'running' | 'paused' | 'done' | 'failed' | 'cancelled';

export interface CopyJob {
  id: string;
  batchId: string | null;
  titleId: string;
  label: string;
  source: string;
  sourcePath: string;
  destination: string;
  destPath: string;
  status: CopyStatus;
  bytesTotal: number;
  bytesDone: number;
  progress: number;
  attempts: number;
  error: string | null;
  note: string | null;
  /** `kept` (asked for by hand) or `cached` (picked by the automatic cache). Older servers: absent. */
  kind?: CopyKind;
  /** Why the cache picked it ("Next up for Joe"); empty for a kept copy. */
  reason?: string;
  score?: number;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
}

export type CopyKind = 'kept' | 'cached';

/** The automatic local cache's settings (it is off unless an admin turns it on). */
export interface AutoCacheSettings {
  enabled: boolean;
  /** GB the cached copies may use together; null: only the free space limits it. */
  limitGb: number | null;
  keepFreeGb: number;
  keepFreePercent: number;
  staleDays: number;
}

export type CacheStateCode = 'off' | 'noDestination' | 'noDisk' | 'idle' | 'filling' | 'full' | 'diskLow';

/** What the cache is doing, as the server's latest round saw it. */
export interface CacheState {
  state: CacheStateCode;
  message: string;
  checkedAt: string | null;
  cachedBytes: number;
  keptBytes: number;
  freeBytes: number | null;
  totalBytes: number | null;
  limitBytes: number | null;
  reserveBytes: number | null;
  active: number;
  queued: number;
  removed: number;
  removedBytes: number;
}

/** A copy on local disk. */
export interface LocalCopy {
  fileId: string;
  titleId: string;
  label: string;
  kind: CopyKind;
  /** Plain words: "Kept by Joe", "Next up for Joe", "On 3 watchlists". */
  reason: string;
  score: number;
  bytes: number;
  source: string | null;
  createdAt: string;
  wantedAt: string;
  lastPlayed: string | null;
}

export interface CleanedUp {
  at: string;
  titleId: string | null;
  label: string;
  bytes: number;
  why: string;
}

export interface CopySettings {
  destination: string | null;
  moviesFolder: string;
  showsFolder: string;
  libraryFolders: Record<string, string>;
  concurrency: number;
  sourceConcurrency: Record<string, number>;
  bandwidthMbps: number | null;
  /** Absent on servers from before the automatic cache. */
  autoCache?: AutoCacheSettings;
}

export interface CopyOverview {
  settings: CopySettings;
  /** The cache's status; null before its first round, absent on older servers. */
  autoCache?: CacheState | null;
  cleanedUp?: CleanedUp[];
  localCopies?: Partial<Record<CopyKind, { files: number; bytes: number }>>;
  destinationRunning: boolean;
  localSources: { name: string; root: string | null }[];
  libraries: { id: string; name: string; kind: string }[];
  counts: Record<string, { jobs: number; bytes: number; bytesDone: number }>;
}

export interface CopySettingsInput {
  destination?: string;
  newRoot?: string;
  newName?: string;
  moviesFolder?: string;
  showsFolder?: string;
  libraryFolders?: Record<string, string>;
  concurrency?: number;
  /** MB/s; null or 0 = no cap. */
  bandwidthMbps?: number | null;
  autoCache?: {
    enabled?: boolean;
    /** GB; null or 0 = no limit besides the free space. */
    limitGb?: number | null;
    keepFreeGb?: number;
    keepFreePercent?: number;
    staleDays?: number;
  };
}

export interface Queued {
  batchId: string | null;
  created: number;
  bytes: number;
  skipped: { titleId: string; title: string; reason: string }[];
}

export const copyKeys = {
  overview: ['admin', 'copy'] as const,
  jobs: ['admin', 'copy', 'jobs'] as const,
  files: ['admin', 'copy', 'files'] as const,
};

export const useCopyOverview = () =>
  useQuery({ queryKey: copyKeys.overview, queryFn: ({ signal }) => api.get<CopyOverview>('/admin/copy', undefined, signal), refetchInterval: 5000, staleTime: 2000 });

export const useCopyJobs = () =>
  useQuery({
    queryKey: copyKeys.jobs,
    queryFn: ({ signal }) => api.get<{ jobs: CopyJob[] }>('/admin/copy/jobs', undefined, signal),
    select: (d) => d.jobs,
    // quick while something moves, relaxed otherwise
    refetchInterval: (q) => (q.state.data?.jobs.some((j) => j.status === 'running') ? 2000 : 6000),
    staleTime: 1000,
  });

export const useLocalCopies = () =>
  useQuery({
    queryKey: copyKeys.files,
    queryFn: ({ signal }) => api.get<{ files: LocalCopy[] }>('/admin/copy/files', undefined, signal),
    select: (d) => d.files,
    refetchInterval: 15000,
    staleTime: 5000,
  });

/** Keeps a copy (nothing cleans it up) or lets go of it (the cache may clean it up). */
export function useKeepCopy() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ fileId, kept }: { fileId: string; kept: boolean }) => api.put<LocalCopy>(`/admin/copy/files/${fileId}/keep`, { kept }),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: copyKeys.files });
      void qc.invalidateQueries({ queryKey: copyKeys.overview });
    },
  });
}

export function useSaveCopySettings() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: CopySettingsInput) => api.put<{ settings: CopySettings; restartRequired: boolean }>('/admin/copy/settings', b),
    onSuccess: () => qc.invalidateQueries({ queryKey: copyKeys.overview }),
  });
}

export function useQueueCopy() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { titleIds: string[]; fileId?: string | null }) => api.post<Queued>('/admin/copy/jobs', { titleIds: b.titleIds, ...(b.fileId ? { fileId: b.fileId } : {}) }),
    onSuccess: () => qc.invalidateQueries({ queryKey: copyKeys.overview }),
  });
}

export type CopyAction = 'pause' | 'resume' | 'cancel' | 'retry';

export function useCopyAction() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, action }: { id: string; action: CopyAction }) => api.post<CopyJob>(`/admin/copy/jobs/${id}/${action}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: copyKeys.overview }),
  });
}

export function useClearFinishedCopies() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: () => api.del<{ removed: number }>('/admin/copy/jobs/finished'),
    onSuccess: () => qc.invalidateQueries({ queryKey: copyKeys.overview }),
  });
}

/** The actions that make sense for a job in this state. */
export function actionsFor(status: CopyStatus): CopyAction[] {
  switch (status) {
    case 'queued':
    case 'running':
      return ['pause', 'cancel'];
    case 'paused':
      return ['resume', 'cancel'];
    case 'failed':
    case 'cancelled':
      return ['retry'];
    default:
      return [];
  }
}

/** "Queued 3 files (12.4 GB); skipped 1: already on local storage" for the toast after a request. */
export function queuedMessage(q: Queued, fmtBytes: (n: number) => string): string {
  const files = (n: number) => `${n} ${n === 1 ? 'file' : 'files'}`;
  if (q.created === 0) {
    const why = q.skipped[0]?.reason;
    return why ? `Nothing to copy: ${why}` : 'Nothing to copy';
  }
  const skipped = q.skipped.length ? `; skipped ${q.skipped.length}${q.skipped[0] ? `: ${q.skipped[0].reason}` : ''}` : '';
  return `Queued ${files(q.created)} (${fmtBytes(q.bytes)})${skipped}`;
}

export function copyErrorText(e: unknown): string {
  return e instanceof ApiError ? e.message : e instanceof Error ? e.message : 'Something went wrong';
}

// ---- the automatic cache ---------------------------------------------------------------------

/** A limit typed as a number and a unit, in GB for the server; null for empty (no limit), 'bad' otherwise. */
export function gbFromInput(value: string, unit: 'GB' | 'TB'): number | null | 'bad' {
  const v = value.trim();
  if (v === '') return null;
  const n = Number(v);
  if (!isFinite(n) || n < 0) return 'bad';
  if (n === 0) return null;
  return unit === 'TB' ? n * 1000 : n;
}

/** The limit as the text and unit to show: 10000 GB reads as "10" TB, 250 as "250" GB. */
export function limitParts(gb: number | null | undefined): { value: string; unit: 'GB' | 'TB' } {
  if (!gb || gb <= 0) return { value: '', unit: 'TB' };
  if (gb >= 1000 && Number.isInteger(gb / 100)) return { value: String(gb / 1000), unit: 'TB' };
  return { value: String(gb), unit: 'GB' };
}

export function cacheTone(state: CacheStateCode | undefined): Tone {
  switch (state) {
    case 'filling':
      return 'accent';
    case 'idle':
      return 'ok';
    case 'full':
    case 'noDestination':
      return 'warn';
    case 'diskLow':
    case 'noDisk':
      return 'bad';
    default:
      return 'muted';
  }
}

export function cacheStateLabel(state: CacheStateCode | undefined): string {
  switch (state) {
    case 'filling':
      return 'Filling';
    case 'idle':
      return 'Up to date';
    case 'full':
      return 'Full';
    case 'diskLow':
      return 'Disk low, paused';
    case 'noDisk':
      return "Can't read the disk";
    case 'noDestination':
      return 'No destination';
    default:
      return 'Off';
  }
}

/** The button on a copy: kept ones can be let go of, cached ones kept. */
export function keepAction(kind: CopyKind): { label: string; kept: boolean } {
  return kind === 'kept' ? { label: "Don't keep", kept: false } : { label: 'Keep', kept: true };
}

/** Copies the cache queued, in the order they will be copied: best score first. */
export function comingNext(jobs: CopyJob[], limit = 20): CopyJob[] {
  return jobs
    .filter((j) => j.kind === 'cached' && (j.status === 'queued' || j.status === 'running'))
    .sort((a, b) => (a.status === 'running' ? 0 : 1) - (b.status === 'running' ? 0 : 1) || (b.score ?? 0) - (a.score ?? 0))
    .slice(0, limit);
}
