import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';

export interface YtVideoItem {
  id: string;
  title: string;
  channel?: string | null;
  channelId?: string | null;
  duration?: number | null;
  thumbnail: string;
  viewCount?: number | null;
  timestamp?: number | null;
  live?: boolean;
  upcoming?: boolean;
  short?: boolean;
  /** How far this profile got, seconds. */
  positionS?: number;
  finished?: boolean;
}

export interface YtChannel {
  id: string;
  name: string;
  avatar?: string | null;
  banner?: string | null;
  subscribers?: number | null;
  description?: string | null;
}

export interface YtChapter {
  start: number;
  end: number;
  title: string;
}

export interface YtVideo {
  id: string;
  title: string;
  channel?: string | null;
  channelId?: string | null;
  duration?: number | null;
  description?: string | null;
  thumbnail: string;
  viewCount?: number | null;
  likeCount?: number | null;
  uploadDate?: string | null;
  live: boolean;
  chapters: YtChapter[];
  height?: number | null;
}

export interface YtStatus {
  enabled: boolean;
  available: boolean;
  restricted?: boolean;
  signedIn?: boolean;
  account?: 'profile' | 'server' | null;
  serverAccount?: boolean;
  needsSignIn?: boolean;
  markWatched?: boolean;
  linkedAt?: string | null;
  checkedAt?: string | null;
  error?: string | null;
  ytdlp?: { ready: boolean; version?: string | null; jsRuntime?: string | null; error?: string | null };
}

export interface YtSection {
  items: YtVideoItem[];
  error?: string;
  code?: string;
}

export interface YtHome {
  continue: YtVideoItem[];
  subscriptions: YtSection;
  recommended: YtSection;
  /** youtube: the account's own picks; tachyon: built from what the profile watches. */
  recommendedBy?: 'youtube' | 'tachyon';
  account: 'profile' | 'server' | null;
}

export interface YtPlay {
  id: string;
  url: string;
  hlsUrl: string;
  mime: string;
  live: boolean;
  startMs: number;
  durationMs: number | null;
  video: YtVideo;
}

export type YtFeed = 'subscriptions' | 'recommended' | 'watch-later' | 'liked' | 'history';

export const YT_STATUS = ['youtube', 'status'] as const;

export function useYouTubeStatus() {
  return useQuery({ queryKey: YT_STATUS, queryFn: () => api.get<YtStatus>('/youtube/status'), staleTime: 60_000, retry: false });
}

export function useYouTubeHome(enabled: boolean) {
  return useQuery({ queryKey: ['youtube', 'home'], queryFn: () => api.get<YtHome>('/youtube/home'), enabled, staleTime: 5 * 60_000, retry: false });
}

export function useYouTubeFeed(feed: YtFeed, enabled: boolean) {
  return useQuery({
    queryKey: ['youtube', 'feed', feed],
    queryFn: () => api.get<{ items: YtVideoItem[] }>(`/youtube/feed/${feed}`, { limit: 60 }),
    enabled,
    staleTime: 5 * 60_000,
    retry: false,
  });
}

export function useYouTubeSearch(q: string) {
  return useQuery({
    queryKey: ['youtube', 'search', q],
    queryFn: () => api.get<{ items: YtVideoItem[] }>('/youtube/search', { q, limit: 40 }),
    enabled: q.trim().length > 0,
    staleTime: 30 * 60_000,
    placeholderData: keepPreviousData,
    retry: false,
  });
}

export function useYouTubeChannel(id: string) {
  return useQuery({
    queryKey: ['youtube', 'channel', id],
    queryFn: () => api.get<{ channel: YtChannel | null; title?: string | null; items: YtVideoItem[] }>(`/youtube/channel/${encodeURIComponent(id)}`, { limit: 60 }),
    staleTime: 10 * 60_000,
    retry: false,
  });
}

function useInvalidateAll() {
  const qc = useQueryClient();
  return (s: YtStatus) => {
    qc.setQueryData(YT_STATUS, s);
    void qc.invalidateQueries({ queryKey: ['youtube'], predicate: (q) => q.queryKey[1] !== 'status' });
  };
}

export function useYouTubeLink() {
  const done = useInvalidateAll();
  return useMutation({ mutationFn: (cookies: string) => api.post<YtStatus>('/youtube/link', { cookies }), onSuccess: done });
}

export function useYouTubeUnlink() {
  const done = useInvalidateAll();
  return useMutation({ mutationFn: () => api.del<YtStatus>('/youtube/link'), onSuccess: done });
}

export function useYouTubePrefs() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (p: { markWatched: boolean }) => api.put<YtStatus>('/youtube/link', p),
    onSuccess: (s) => qc.setQueryData(YT_STATUS, s),
  });
}

export function useForgetYouTube() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => api.del(`/youtube/progress/${id}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['youtube', 'home'] }),
  });
}

/** "Not interested" in a video or a whole channel: Tachyon's recommendations leave it out. */
export function useNotInterested() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { videoId?: string; channelId?: string }) => api.post('/youtube/not-interested', b),
    onSuccess: (_r, b) =>
      qc.setQueryData<YtHome>(['youtube', 'home'], (h) =>
        h ? { ...h, recommended: { ...h.recommended, items: h.recommended.items.filter((v) => v.id !== b.videoId && (!b.channelId || v.channelId !== b.channelId)) } } : h,
      ),
  });
}

export const playYouTube = (id: string, body: { startS?: number; restart?: boolean; maxHeight?: number } = {}) =>
  api.post<YtPlay>(`/youtube/videos/${id}/play`, body);

export const reportYouTube = (id: string, positionS: number, durationS?: number, keepalive = false) =>
  api.post(`/youtube/videos/${id}/progress`, { positionS, durationS }, { keepalive });

export const stopYouTube = (session: string) => api.post(`/youtube/sessions/${session}/stop`, {}, { keepalive: true });

// ---- formatting ------------------------------------------------------------------------------

export function fmtDuration(s?: number | null): string {
  if (!s || s <= 0) return '';
  const t = Math.round(s);
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const sec = t % 60;
  const mm = h > 0 ? String(m).padStart(2, '0') : String(m);
  return `${h > 0 ? `${h}:` : ''}${mm}:${String(sec).padStart(2, '0')}`;
}

export function fmtViews(n?: number | null): string {
  if (n == null) return '';
  if (n >= 1e9) return `${(n / 1e9).toFixed(n >= 1e10 ? 0 : 1)}B views`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(n >= 1e7 ? 0 : 1)}M views`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(n >= 1e4 ? 0 : 1)}K views`;
  return `${n} view${n === 1 ? '' : 's'}`;
}

export function fmtAgo(ts?: number | null, now = Date.now()): string {
  if (!ts) return '';
  const d = Math.max(0, now / 1000 - ts);
  const unit = (n: number, w: string) => `${n} ${w}${n === 1 ? '' : 's'} ago`;
  if (d < 3600) return unit(Math.max(1, Math.floor(d / 60)), 'minute');
  if (d < 86400) return unit(Math.floor(d / 3600), 'hour');
  if (d < 86400 * 30) return unit(Math.floor(d / 86400), 'day');
  if (d < 86400 * 365) return unit(Math.floor(d / (86400 * 30)), 'month');
  return unit(Math.floor(d / (86400 * 365)), 'year');
}

export function fmtSubscribers(n?: number | null): string {
  if (n == null) return '';
  return fmtViews(n).replace(/views?$/, n === 1 ? 'subscriber' : 'subscribers');
}
