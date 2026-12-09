import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';
import { useAct } from './api';
import type { AdminChannel, FillerList, ImportReport, LineupSuggestion, ReplanResult, ScheduleResponse, SyndicateSummary, TemplateDraft, TunarrSummary } from './channels';

export const ck = {
  list: ['admin', 'channels'] as const,
  fillers: ['admin', 'channels', 'filler-lists'] as const,
  schedule: (id: number, from: string, days: number) => ['admin', 'channels', 'schedule', id, from, days] as const,
  report: (source: string) => ['admin', 'channels', 'report', source] as const,
};

export const useChannels = () =>
  useQuery({ queryKey: ck.list, queryFn: ({ signal }) => api.get<{ items: AdminChannel[] }>('/admin/channels', undefined, signal), select: (d) => d.items, refetchInterval: 30_000 });

export const useFillerLists = () =>
  useQuery({ queryKey: ck.fillers, queryFn: ({ signal }) => api.get<{ items: FillerList[] }>('/admin/channels/filler-lists', undefined, signal), select: (d) => d.items, staleTime: 60_000 });

export const useSchedule = (id: number | undefined, from: string | undefined, days = 1) =>
  useQuery({
    queryKey: ck.schedule(id ?? 0, from ?? '', days),
    queryFn: ({ signal }) => api.get<ScheduleResponse>(`/admin/channels/${id}/schedule`, { from, days }, signal),
    enabled: id !== undefined,
    staleTime: 5_000,
  });

/** The latest import report for a source (404 until an import has run). */
export const useImportReport = (source: 'tunarr' | 'syndicate', enabled = true) =>
  useQuery({ queryKey: ck.report(source), queryFn: ({ signal }) => api.get<ImportReport>('/admin/channels/import/report', { source }, signal), enabled, retry: false });

const all = [ck.list];

export const useSaveChannel = () =>
  useAct(
    ({ id, body }: { id?: number; body: Record<string, unknown> }) => (id ? api.patch<AdminChannel>(`/admin/channels/${id}`, body) : api.post<AdminChannel>('/admin/channels', body)),
    all,
    (_, v) => (v.id ? 'Channel saved.' : 'Channel created.'),
  );
export const useDeleteChannel = () => useAct((id: number) => api.del(`/admin/channels/${id}`), all, 'Channel deleted.');
export const useToggleChannel = () => useAct(({ id, enabled }: { id: number; enabled: boolean }) => api.patch(`/admin/channels/${id}`, { enabled }), all);

const replanText = (r: ReplanResult) => `Replanned ${r.daysPlanned} ${r.daysPlanned === 1 ? 'day' : 'days'} on ${r.channelsPlanned} ${r.channelsPlanned === 1 ? 'channel' : 'channels'}.`;
export const useReplan = () => useAct((id: number | null) => (id === null ? api.post<ReplanResult>('/admin/channels/replan') : api.post<ReplanResult>(`/admin/channels/${id}/replan`)), [['admin', 'channels']], replanText);

export interface TunarrInput { baseUrl: string; ownServers: string[]; allowFriendServers: boolean }
export const useImportTunarr = () => useAct((b: TunarrInput) => api.post<TunarrSummary>('/admin/channels/import/tunarr', b), [['admin', 'channels']]);
export const useImportSyndicate = () => useAct((text: string) => api.postText<SyndicateSummary>('/admin/channels/import/syndicate', text), [['admin', 'channels']]);

export const useDraftChannel = () => useAct(({ brief, classification }: { brief: string; classification?: string }) => api.post<TemplateDraft>('/admin/channels/ai/channel', { brief, classification }), []);
export const useSuggestLineup = () => useAct(({ count, firstNumber }: { count: number; firstNumber: number }) => api.post<{ items: LineupSuggestion[] }>('/admin/channels/ai/lineup', { count, firstNumber }), []);
