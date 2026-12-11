import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export type IssueKind = 'video' | 'audio' | 'subtitle' | 'other';

export const issueKinds: { kind: IssueKind; label: string }[] = [
  { kind: 'video', label: 'Video' },
  { kind: 'audio', label: 'Audio' },
  { kind: 'subtitle', label: 'Subtitles' },
  { kind: 'other', label: 'Something else' },
];

export interface Issue {
  id: string;
  reportedBy: string;
  mine: boolean;
  titleId: string | null;
  title: string;
  mediaType: 'movie' | 'tv';
  season: number | null;
  episode: number | null;
  kind: IssueKind;
  /** The problem picked from the list, if one was. */
  problem?: string | null;
  kindLabel: string;
  status: 'open' | 'resolved';
  resolvedBy: string | null;
  createdAt: string;
  updatedAt: string;
  comments: number;
}

export interface IssueDetail extends Issue {
  thread: { id: string; user: string | null; mine: boolean; message: string; createdAt: string }[];
  canManage: boolean;
}

export const useIssueCount = () =>
  useQuery({ queryKey: ['issues', 'count'], queryFn: ({ signal }) => api.get<{ open: number; canManage: boolean; canReport: boolean }>('/issues/count', undefined, signal), staleTime: 60_000, retry: false });

export const useIssues = (scope: 'mine' | 'all', status: 'open' | 'resolved' | 'all') =>
  useQuery({ queryKey: ['issues', 'list', scope, status], queryFn: ({ signal }) => api.get<{ items: Issue[]; canManage: boolean }>('/issues', { scope, status }, signal) });

export const useIssue = (id: string | null) =>
  useQuery({ queryKey: ['issues', 'one', id], queryFn: ({ signal }) => api.get<IssueDetail>(`/issues/${id}`, undefined, signal), enabled: !!id });

function useIssueMutation<V, R = unknown>(fn: (v: V) => Promise<R>) {
  const qc = useQueryClient();
  return useMutation({ mutationFn: fn, onSuccess: () => void qc.invalidateQueries({ queryKey: ['issues'] }) });
}

/** A problem to pick when reporting ("Wrong audio language"), from the server's list. */
export interface IssueProblem { key: string; kind: IssueKind; label: string }

export const useIssueProblems = (enabled = true) =>
  useQuery({ queryKey: ['issues', 'problems'], queryFn: ({ signal }) => api.get<{ items: IssueProblem[] }>('/issues/problems', undefined, signal), staleTime: Infinity, enabled });

export const useReportIssue = () =>
  useIssueMutation((b: { titleId: string; kind?: IssueKind; problem?: string; message?: string; season?: number; episode?: number }) => api.post<{ id: string }>('/issues', b));
export const useComment = () => useIssueMutation(({ id, message }: { id: string; message: string }) => api.post(`/issues/${id}/comments`, { message }));
export const useIssueAction = () => useIssueMutation(({ id, action }: { id: string; action: 'resolve' | 'reopen' }) => api.post(`/issues/${id}/${action}`));
export const useDeleteIssue = () => useIssueMutation((id: string) => api.del(`/issues/${id}`));

/** "Subtitles · S02E05" for lists. */
export function issueWhere(i: Pick<Issue, 'season' | 'episode'>): string {
  if (i.season != null && i.episode != null) return `S${String(i.season).padStart(2, '0')}E${String(i.episode).padStart(2, '0')}`;
  if (i.season != null) return `Season ${i.season}`;
  return '';
}
