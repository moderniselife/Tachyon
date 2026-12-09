import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api, ApiError } from '../api/client';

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
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface CopySettings {
  destination: string | null;
  moviesFolder: string;
  showsFolder: string;
  libraryFolders: Record<string, string>;
  concurrency: number;
  sourceConcurrency: Record<string, number>;
  bandwidthMbps: number | null;
}

export interface CopyOverview {
  settings: CopySettings;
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
