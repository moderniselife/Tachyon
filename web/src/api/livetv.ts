import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export interface Programme {
  id: string;
  channelId: string;
  start: string;
  stop: string;
  title: string;
  subtitle: string | null;
  description: string | null;
  episodeNum: string | null;
  categories: string[];
  icon: string | null;
  isNew: boolean;
  isPremiere: boolean;
  recordingId: string | null;
  recordingState: RecordingState | null;
}

export interface Channel {
  id: string;
  tunerId: string;
  tunerName: string;
  number: string;
  name: string;
  logo: string | null;
  hd: boolean;
  groupTitle: string | null;
  enabled: boolean;
  favourite: boolean;
  network?: ChannelNetwork | null;
  now?: Programme | null;
  next?: Programme | null;
}

export interface ChannelNetwork {
  id: string;
  name: string;
  /** #rrggbb; null means the viewer's accent colour. */
  colour: string | null;
}

export interface NetworkSummary {
  id: string;
  name: string;
  colour: string | null;
  logo: string | null;
  logoChannelId: string | null;
  channelCount: number;
  onNowCount: number;
  /** Pictures of what is on now. */
  thumbs: string[];
}

export interface NetworkDetail extends NetworkSummary {
  channels: Channel[];
}

export type RecordingState = 'scheduled' | 'conflict' | 'recording' | 'recorded' | 'failed' | 'cancelled';

export interface Recording {
  id: string;
  ruleId: string | null;
  channelId: string | null;
  programmeId: string | null;
  channelName: string;
  title: string;
  subtitle: string | null;
  description: string | null;
  episodeNum: string | null;
  icon: string | null;
  isNew: boolean;
  start: string;
  stop: string;
  padBeforeSecs: number;
  padAfterSecs: number;
  state: RecordingState;
  detail: string | null;
  filePath: string | null;
  sizeBytes: number | null;
  titleId: string | null;
}

export interface Rule {
  id: string;
  kind: 'series' | 'keyword';
  title: string | null;
  keyword: string | null;
  channelId: string | null;
  newOnly: boolean;
  padBeforeSecs: number;
  padAfterSecs: number;
  keepLast: number | null;
  enabled: boolean;
}

export interface Guide {
  start: string;
  end: string;
  channels: { channelId: string; programmes: Programme[] }[];
}

export interface LiveStatus {
  enabled: boolean;
  canPlay: boolean;
  canRecord: boolean;
  tuners: { id: string; name: string; tunerCount: number; inUse: number; recordings: number; enabled: boolean; channels: number }[];
}

export interface LivePlaySession {
  id: string;
  live: true;
  channel: Channel;
  now: Programme | null;
  next: Programme | null;
  url: string;
  hlsUrl: string;
  mime: string;
  method: 'remux' | 'transcode';
  reasons: string[];
}

export const tvKeys = {
  status: ['tv', 'status'] as const,
  channels: ['tv', 'channels'] as const,
  guide: (start: string, end: string) => ['tv', 'guide', start, end] as const,
  networks: ['tv', 'networks'] as const,
  network: (id: string) => ['tv', 'network', id] as const,
  recordings: ['tv', 'recordings'] as const,
  rules: ['tv', 'rules'] as const,
};

export const useLiveStatus = () =>
  useQuery({ queryKey: tvKeys.status, queryFn: ({ signal }) => api.get<LiveStatus>('/livetv/status', undefined, signal), staleTime: 60_000, retry: false });

/** Channels with what is on now and next; refreshed every minute. */
export const useChannels = () =>
  useQuery({
    queryKey: tvKeys.channels,
    queryFn: ({ signal }) => api.get<{ items: Channel[] }>('/livetv/channels', { nowNext: true }, signal).then((r) => r.items),
    refetchInterval: 60_000,
    staleTime: 30_000,
  });

/** The networks with counts, logo, colour and a few pictures; refreshed every minute. */
export const useNetworks = () =>
  useQuery({
    queryKey: tvKeys.networks,
    queryFn: ({ signal }) => api.get<{ items: NetworkSummary[] }>('/livetv/networks', undefined, signal).then((r) => r.items),
    refetchInterval: 60_000,
    staleTime: 30_000,
  });

/** One network with its channels, each with what is on now and next. */
export const useNetwork = (id: string) =>
  useQuery({ queryKey: tvKeys.network(id), queryFn: ({ signal }) => api.get<NetworkDetail>(`/livetv/networks/${encodeURIComponent(id)}`, undefined, signal), refetchInterval: 60_000, staleTime: 30_000, retry: false });

export const useGuide = (start: string, end: string, enabled = true) =>
  useQuery({
    enabled,
    queryKey: tvKeys.guide(start, end),
    queryFn: ({ signal }) => api.get<Guide>('/livetv/guide', { start, end }, signal),
    placeholderData: keepPreviousData,
    staleTime: 60_000,
  });

export const useRecordings = () =>
  useQuery({ queryKey: tvKeys.recordings, queryFn: ({ signal }) => api.get<{ items: Recording[] }>('/livetv/recordings', undefined, signal).then((r) => r.items), refetchInterval: 30_000 });

export const useRules = () =>
  useQuery({ queryKey: tvKeys.rules, queryFn: ({ signal }) => api.get<{ items: Rule[] }>('/livetv/rules', undefined, signal).then((r) => r.items) });

function useInvalidate() {
  const qc = useQueryClient();
  return () => {
    void qc.invalidateQueries({ queryKey: ['tv', 'recordings'] });
    void qc.invalidateQueries({ queryKey: ['tv', 'rules'] });
    void qc.invalidateQueries({ queryKey: ['tv', 'guide'] });
  };
}

export function useToggleFavourite() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, on }: { id: string; on: boolean }) => (on ? api.put(`/livetv/channels/${id}/favourite`, {}) : api.del(`/livetv/channels/${id}/favourite`)),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: tvKeys.channels });
      void qc.invalidateQueries({ queryKey: ['tv', 'network'] });
    },
  });
}

export function useSchedule() {
  const inv = useInvalidate();
  return useMutation({ mutationFn: (programmeId: string) => api.post<Recording>('/livetv/recordings', { programmeId }), onSuccess: inv });
}

export function useCancelRecording() {
  const inv = useInvalidate();
  return useMutation({ mutationFn: (id: string) => api.del(`/livetv/recordings/${id}`), onSuccess: inv });
}

export function useCreateRule() {
  const inv = useInvalidate();
  return useMutation({ mutationFn: (body: Partial<Rule> & { programmeId?: string }) => api.post<Rule>('/livetv/rules', body), onSuccess: inv });
}

export function useUpdateRule() {
  const inv = useInvalidate();
  return useMutation({ mutationFn: ({ id, ...body }: Partial<Rule> & { id: string }) => api.patch<Rule>(`/livetv/rules/${id}`, body), onSuccess: inv });
}

export function useDeleteRule() {
  const inv = useInvalidate();
  return useMutation({ mutationFn: (id: string) => api.del(`/livetv/rules/${id}`), onSuccess: inv });
}

const timeFmt = new Intl.DateTimeFormat([], { hour: 'numeric', minute: '2-digit' });
const dayFmt = new Intl.DateTimeFormat([], { weekday: 'short', day: 'numeric', month: 'short' });
export const fmtTime = (iso: string | number): string => timeFmt.format(new Date(iso));
export const fmtDay = (iso: string | number): string => dayFmt.format(new Date(iso));
export const fmtRange = (a: string, b: string): string => `${fmtTime(a)} – ${fmtTime(b)}`;
