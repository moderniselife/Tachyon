import { keepPreviousData, useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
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
  /** What its playlist group says it is ("News", "Kids"). */
  categories?: string[];
  /** Where this feed is for ("Brazil"), when its playlist says. */
  region?: string | null;
  now?: Programme | null;
  next?: Programme | null;
  /** How reliably it starts, once it has been tried. */
  health?: import('../lib/channelHealth').ChannelHealth | null;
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
  /** A shelf's worth of its channels (on now with a picture first), when asked for. */
  preview?: Channel[];
}

export interface CategoryCount {
  name: string;
  count: number;
}

export interface NetworkDetail extends NetworkSummary {
  /** One page of its channels. */
  channels: Channel[];
  /** How many match (more pages when bigger than what came). */
  total?: number;
  categories?: CategoryCount[];
}

/** Where a channel comes from: the tuner's name, or "Tachyon channel" for the server's own. */
export const channelSource = (c: Pick<Channel, 'tunerName' | 'network'>): string =>
  c.network?.id === 'your-channels' ? 'Tachyon channel' : c.tunerName;

/** The category of feeds that only play in another country (hidden unless asked for). */
export const GEO_BLOCKED = 'Geo-blocked';

/** Which channels: a network, a category, words in the name, favourites. */
export interface ChannelFilter {
  network?: string | null;
  category?: string | null;
  q?: string;
  fav?: boolean;
}

export interface ChannelPage {
  items: Channel[];
  total: number;
  offset?: number;
}

/** Channels are fetched this many at a time. */
export const CHANNEL_PAGE = 60;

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

/** The networks with counts, logo, colour, a few pictures and a shelf of channels each; refreshed every minute. */
export const useNetworks = () =>
  useQuery({
    queryKey: tvKeys.networks,
    queryFn: ({ signal }) => api.get<{ items: NetworkSummary[] }>('/livetv/networks', { preview: 12 }, signal).then((r) => r.items),
    refetchInterval: 60_000,
    staleTime: 30_000,
  });

/** Where the next page starts, if there is one. */
export function nextOffset<P extends { total?: number }>(last: P, all: P[], count: (p: P) => number): number | undefined {
  const have = all.reduce((n, p) => n + count(p), 0);
  return have < (last.total ?? have) && count(last) > 0 ? have : undefined;
}

/** A network's channels a page at a time, with its categories, narrowed to a category or a search. */
export const useNetworkPages = (id: string, f: { category?: string | null; q?: string } = {}) =>
  useInfiniteQuery({
    queryKey: [...tvKeys.network(id), f.category ?? '', f.q ?? ''],
    queryFn: ({ pageParam, signal }) =>
      api.get<NetworkDetail>(`/livetv/networks/${encodeURIComponent(id)}`, { limit: CHANNEL_PAGE, offset: pageParam, category: f.category || undefined, q: f.q?.trim() || undefined }, signal),
    initialPageParam: 0,
    getNextPageParam: (last, all) => nextOffset(last, all, (p) => p.channels.length),
    refetchInterval: 60_000,
    staleTime: 30_000,
    retry: false,
    placeholderData: keepPreviousData,
  });

/** Channels a page at a time with what is on now and next, filtered. */
export const useChannelPages = (f: ChannelFilter, enabled = true) =>
  useInfiniteQuery({
    enabled,
    queryKey: [...tvKeys.channels, 'pages', f.network ?? '', f.category ?? '', f.q ?? '', !!f.fav],
    queryFn: ({ pageParam, signal }) =>
      api.get<ChannelPage>(
        '/livetv/channels',
        { nowNext: true, limit: CHANNEL_PAGE, offset: pageParam, network: f.network || undefined, category: f.category || undefined, q: f.q?.trim() || undefined, favourites: f.fav || undefined },
        signal,
      ),
    initialPageParam: 0,
    getNextPageParam: (last, all) => nextOffset(last, all, (p) => p.items.length),
    refetchInterval: 60_000,
    staleTime: 30_000,
    placeholderData: keepPreviousData,
  });

/** Channels matching a search (name or number), for the search page. */
export const useChannelSearch = (q: string, enabled = true, limit = 12) =>
  useQuery({
    enabled: enabled && q.trim().length > 0,
    queryKey: [...tvKeys.channels, 'search', q.trim(), limit],
    queryFn: ({ signal }) =>
      api.get<ChannelPage>('/livetv/channels', { nowNext: true, limit, offset: 0, q: q.trim() }, signal),
    staleTime: 30_000,
    placeholderData: keepPreviousData,
  });

/** The channels either side of one (same network), for flicking up and down while watching. */
export const useNeighbours = (id: string, network: string | null | undefined) =>
  useQuery({
    queryKey: [...tvKeys.channels, 'around', id, network ?? ''],
    queryFn: ({ signal }) => api.get<ChannelPage>('/livetv/channels', { around: id, limit: 41, network: network || undefined }, signal).then((r) => r.items),
    staleTime: 5 * 60_000,
  });

/** The guide between two times, for these channels (none: all of them; keep it to what is shown). */
export const useGuide = (start: string, end: string, enabled = true, channelIds?: string[]) =>
  useQuery({
    enabled: enabled && (channelIds === undefined || channelIds.length > 0),
    queryKey: [...tvKeys.guide(start, end), channelIds?.join(',') ?? 'all'],
    queryFn: ({ signal }) => api.get<Guide>('/livetv/guide', { start, end, channelIds: channelIds?.join(',') || undefined }, signal),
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
