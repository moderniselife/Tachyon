import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import { isMoving, type Lifecycle, type QuotaState, type RequestProgress } from '../lib/requestFlow';

export interface RequestsStatus {
  enabled: boolean;
  canRequest: boolean;
  /** Music can be requested (Tachyon's own requests are set up). */
  music?: boolean;
  /** Audiobooks and e-books can be requested. */
  books?: boolean;
}

export type SeerrStatus = 'none' | 'pending' | 'processing' | 'partial' | 'available';

export interface RequestHit {
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  overview: string | null;
  poster: string | null;
  status: SeerrStatus;
  titleId: string | null;
}

export interface EpisodeRef {
  season: number;
  episode: number;
}

export interface MissingEpisode {
  episode: number;
  name: string | null;
  airDate: string | null;
  still: string | null;
  /** Why it counts as missing though the library has it: "Only in German". */
  reason?: string;
}

export interface MissingSeason {
  number: number;
  name: string | null;
  airDate: string | null;
  /** Aired episodes. */
  episodeCount: number;
  haveCount: number;
  wholeSeasonMissing: boolean;
  missing: MissingEpisode[];
  /** Set when everything missing here is in another language. */
  reason?: string;
}

export interface UpcomingSeason {
  number: number;
  name: string | null;
  airDate: string | null;
  /** False: TMDB doesn't list it yet; the show is still running, so it's expected. */
  announced: boolean;
}

/** `GET /titles/{id}/missing`: what TMDB says has aired against what the library has. */
export interface MissingReport {
  tmdbId: number;
  seasons: MissingSeason[];
  upcoming: { season: number; episode: number; name: string | null; airDate: string } | null;
  /** Seasons with nothing out yet (announced by TMDB, or the next one of a show still running). */
  upcomingSeasons?: UpcomingSeason[];
  /** Open requests for the show: `all` means the whole show. */
  requested: { all: boolean; seasons: number[]; episodes: EpisodeRef[] };
}

export interface MediaRequest {
  id: string;
  user: string;
  mediaType: 'movie' | 'tv';
  tmdbId: number;
  title: string;
  year: number | null;
  poster: string | null;
  /** Whole seasons asked for; with no `episodes` either, the whole show. */
  seasons: number[] | null;
  /** Single episodes asked for. */
  episodes?: EpisodeRef[] | null;
  /** Parts that have arrived: `S2` for a season, `S2E3` for an episode. */
  fulfilled?: string[];
  status: 'pending' | 'approved' | 'searching' | 'sent' | 'declined' | 'failed' | 'available';
  createdAt: string;
  titleId: string | null;
  /** `native` (Tachyon finds a release itself) or `seerr`. */
  backend?: 'native' | 'seerr';
  /** What happened last (the release sent, or why nothing fit). */
  detail?: string | null;
  lifecycle?: Lifecycle;
  userId?: string;
  mine?: boolean;
  declineReason?: string | null;
  decidedBy?: string | null;
  canRetry?: boolean;
  /** Parts (`S01E02`, `S01`) the last search found no fitting release for; manage-request views only. */
  missedParts?: string[];
  /** Where its download is (older servers send none). */
  progress?: RequestProgress | null;
  /** The title in the library, when it is there but hidden because of its language. */
  hiddenTitleId?: string | null;
}

export const rkeys = {
  status: ['requests', 'status'] as const,
  search: (q: string) => ['requests', 'search', q] as const,
  list: (scope: string) => ['requests', 'list', scope] as const,
};

export const useRequestsStatus = () =>
  useQuery({ queryKey: rkeys.status, queryFn: ({ signal }) => api.get<RequestsStatus>('/requests/status', undefined, signal), staleTime: 60_000 });
export const useRequestSearch = (q: string, enabled: boolean) =>
  useQuery({
    queryKey: rkeys.search(q),
    queryFn: ({ signal }) => api.get<{ items: RequestHit[] }>('/requests/search', { q }, signal),
    enabled: enabled && q.trim().length > 1,
    placeholderData: keepPreviousData,
  });
/** TMDB matches for the search page: gives up after 5 s so a slow TMDB never holds the page. */
export const useTmdbSearch = (q: string, enabled: boolean) =>
  useQuery({
    queryKey: ['requests', 'tmdb-search', q] as const,
    queryFn: async ({ signal }) => {
      const limit = new AbortController();
      const stop = () => limit.abort();
      const timer = setTimeout(stop, 5000);
      signal.addEventListener('abort', stop);
      try {
        return await api.get<{ items: RequestHit[] }>('/requests/search', { q }, limit.signal);
      } finally {
        clearTimeout(timer);
        signal.removeEventListener('abort', stop);
      }
    },
    enabled: enabled && q.trim().length > 1,
    staleTime: 5 * 60_000,
    retry: false,
  });

/** Whether "Skip the queue" would do something: it waits to be looked for, or in the debrid service's queue. */
export const skippable = (r: Pick<MediaRequest, 'backend' | 'status' | 'detail' | 'progress'>): boolean =>
  r.backend === 'native' && (r.status === 'searching' || (r.status === 'approved' && r.progress?.state !== 'waiting') || (r.status === 'sent' && !!r.progress?.canSkipQueue));

/** Seasons of a show by TMDB id, for a show the library doesn't have. */
export const useShowSeasons = (tmdbId: number, enabled: boolean) =>
  useQuery({
    queryKey: ['requests', 'seasons', tmdbId] as const,
    queryFn: ({ signal }) => api.get<MissingReport>(`/requests/shows/${tmdbId}/seasons`, undefined, signal),
    enabled,
    staleTime: 60_000,
    retry: false,
  });
/** A list with something downloading looks again this often, so its bar moves. */
const MOVING_REFRESH_MS = 10_000;
export const useMyRequests = (scope: 'mine' | 'all' = 'mine', status?: string, refetchInterval?: number) =>
  useQuery<{ items: MediaRequest[] }>({ refetchInterval: refetchInterval ?? ((q) => (isMoving(q.state.data?.items) ? MOVING_REFRESH_MS : false)), queryKey: [...rkeys.list(scope), status ?? ''], queryFn: ({ signal }) => api.get<{ items: MediaRequest[] }>('/requests', scope === 'all' ? { scope, status } : undefined, signal) });

/** Missing seasons and episodes of a show in the library (off when `enabled` is false). */
export const useMissing = (titleId: string | undefined, enabled: boolean) =>
  useQuery({
    queryKey: ['requests', 'missing', titleId ?? ''] as const,
    queryFn: ({ signal }) => api.get<MissingReport>(`/titles/${titleId}/missing`, undefined, signal),
    enabled: enabled && !!titleId,
    staleTime: 5 * 60_000,
    retry: false,
  });

export function useCreateRequest() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { mediaType: 'movie' | 'tv'; tmdbId: number; seasons?: number[]; episodes?: EpisodeRef[] }) => api.post<{ id: string; title: string; status: string }>('/requests', b),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests'] }),
  });
}

export function useCancelRequest() {
  const qc = useQueryClient();
  return useMutation({ mutationFn: (id: string) => api.del(`/requests/${id}`), onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests'] }) });
}

export const statusLabel: Record<string, string> = {
  none: 'Not requested',
  pending: 'Waiting for approval',
  processing: 'Downloading',
  partial: 'Partly available',
  available: 'Available',
  approved: 'Approved',
  searching: 'Searching',
  sent: 'Downloading',
  declined: 'Declined',
  failed: 'Not found yet',
};

/** Whether an open request already covers a season (and, given, one of its episodes). */
export function isRequested(r: MissingReport['requested'], season: number, episode?: number): boolean {
  return r.all || r.seasons.includes(season) || (episode != null && r.episodes.some((e) => e.season === season && e.episode === episode));
}

/** "3 episodes only in German" for the missing episodes the library has in another language; null when there are none. */
export function foreignMissingNote(report: Pick<MissingReport, 'seasons'>): string | null {
  const by = new Map<string, number>();
  for (const s of report.seasons) for (const m of s.missing) if (m.reason) by.set(m.reason, (by.get(m.reason) ?? 0) + 1);
  if (by.size === 0) return null;
  return [...by].map(([reason, n]) => `${n} ${n === 1 ? 'episode' : 'episodes'} ${reason.charAt(0).toLowerCase()}${reason.slice(1)}`).join(', ');
}

/** What "Request all" would ask for: whole seasons that have nothing here, single episodes of the rest. */
export function missingParts(report: MissingReport, skip: (season: MissingSeason) => boolean = () => false): { seasons: number[]; episodes: EpisodeRef[] } {
  const seasons: number[] = [];
  const episodes: EpisodeRef[] = [];
  for (const s of report.seasons) {
    if (skip(s) || isRequested(report.requested, s.number)) continue;
    if (s.wholeSeasonMissing) seasons.push(s.number);
    else for (const e of s.missing) if (!isRequested(report.requested, s.number, e.episode)) episodes.push({ season: s.number, episode: e.episode });
  }
  return { seasons, episodes };
}

/** The parts of a request in words: "Seasons 2, 3 and episodes S1E4, S1E5", or "All seasons". */
export function requestParts(r: Pick<MediaRequest, 'mediaType' | 'seasons' | 'episodes'>): string {
  if (r.mediaType !== 'tv') return '';
  const seasons = r.seasons ?? [];
  const eps = r.episodes ?? [];
  if (seasons.length === 0 && eps.length === 0) return 'All seasons';
  const parts: string[] = [];
  if (seasons.length) parts.push(`${seasons.length === 1 ? 'Season' : 'Seasons'} ${seasons.join(', ')}`);
  if (eps.length) parts.push(`${eps.length === 1 ? 'episode' : 'episodes'} ${eps.map((e) => `S${e.season}E${e.episode}`).join(', ')}`);
  const text = parts.join(' and ');
  return text.charAt(0).toUpperCase() + text.slice(1);
}

// ---- approvals, quotas and per-title state ---------------------------------------------------


export interface RequestsMe {
  canRequestMovies: boolean;
  canRequestSeries: boolean;
  canManage: boolean;
  canReportIssues: boolean;
  canManageIssues: boolean;
  quota: { movie: QuotaState | null; tv: QuotaState | null };
  quotaText: { movie: string | null; tv: string | null };
  /** Requests waiting for approval (people who manage requests only). */
  pending: number | null;
}

export const useRequestsMe = () => useQuery({ queryKey: ['requests', 'me'], queryFn: ({ signal }) => api.get<RequestsMe>('/requests/me', undefined, signal), staleTime: 30_000, retry: false });

export interface TitleRequest {
  id: string;
  status: MediaRequest['status'];
  lifecycle: Lifecycle;
  mine: boolean;
  /** Only for people who manage requests, and for your own. */
  requestedBy: string | null;
  seasons: number[] | null;
  episodes: EpisodeRef[] | null;
  canDecide: boolean;
}

/** Open requests for a title by TMDB id (off when `enabled` is false). */
export const useTitleRequests = (mediaType: 'movie' | 'tv', tmdbId: number | null | undefined, enabled: boolean) =>
  useQuery({
    queryKey: ['requests', 'for', mediaType, tmdbId ?? 0] as const,
    queryFn: ({ signal }) => api.get<{ items: TitleRequest[]; canManage: boolean }>(`/requests/for/${mediaType}/${tmdbId}`, undefined, signal),
    enabled: enabled && !!tmdbId,
    staleTime: 30_000,
    retry: false,
  });

export function useDecide() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, action, reason }: { id: string; action: 'approve' | 'decline' | 'retry'; reason?: string }) => api.post(`/requests/${id}/${action}`, reason ? { reason } : {}),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests'] }),
  });
}

export function useBulkDecide() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { ids: string[]; action: 'approve' | 'decline' | 'retry'; reason?: string }) => api.post<{ done: { id: string }[]; failed: { id: string; error: string }[] }>('/requests/bulk', b),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests'] }),
  });
}

export function useEditRequest() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, seasons }: { id: string; seasons: number[] }) => api.put(`/requests/${id}`, { seasons }),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests'] }),
  });
}

/** Open requests for a library title (the title page: movies and shows). */
export const useLibraryTitleRequests = (titleId: string | undefined, enabled: boolean) =>
  useQuery({
    queryKey: ['requests', 'title', titleId ?? ''] as const,
    queryFn: ({ signal }) => api.get<{ items: TitleRequest[]; canManage: boolean }>(`/requests/title/${titleId}`, undefined, signal),
    enabled: enabled && !!titleId,
    staleTime: 30_000,
    retry: false,
  });

// ---- music ----

export interface MusicAlbum {
  mbid: string;
  title: string;
  artist: string;
  artistMbid?: string | null;
  year?: number | null;
  type: string;
  studio: boolean;
  cover: string;
  inLibrary: boolean;
  /** The caller's request status for it, if they asked. */
  requested?: string | null;
}

export interface MusicArtist {
  mbid: string;
  name: string;
  disambiguation?: string | null;
  country?: string | null;
  requested?: string | null;
}

/** A song on an artist's or album's page: `id` is a MusicBrainz recording id or `dz:<id>`. */
export interface MusicSong {
  id: string;
  title: string;
  artist: string;
  album?: string | null;
  seconds?: number | null;
  cover?: string | null;
  position?: number | null;
  inLibrary: boolean;
  requested?: string | null;
}

export interface MusicArtistPage {
  artist: { mbid: string; name: string; image?: string | null; disambiguation?: string | null; country?: string | null };
  requested?: string | null;
  songs: MusicSong[];
  albums: MusicAlbum[];
  otherAlbums: MusicAlbum[];
  singles: MusicAlbum[];
}

export interface MusicAlbumPage {
  album: MusicAlbum;
  songs: MusicSong[];
}

export const musicArtistHref = (mbid: string) => `/music/request/artist/${mbid}`;
export const musicAlbumHref = (mbid: string) => `/music/request/album/${mbid}`;

export const useMusicArtistPage = (mbid: string) =>
  useQuery({
    queryKey: ['requests', 'music', 'artist-page', mbid],
    queryFn: ({ signal }) => api.get<MusicArtistPage>(`/music/catalog/artists/${mbid}`, undefined, signal),
    staleTime: 60_000,
  });

export const useMusicAlbumPage = (mbid: string) =>
  useQuery({
    queryKey: ['requests', 'music', 'album-page', mbid],
    queryFn: ({ signal }) => api.get<MusicAlbumPage>(`/music/catalog/albums/${mbid}`, undefined, signal),
    staleTime: 60_000,
  });

export interface MusicRequest {
  id: string;
  kind: 'album' | 'artist' | 'track';
  mbid: string;
  title: string;
  artist?: string | null;
  year?: number | null;
  cover?: string | null;
  watch: boolean;
  parentId?: string | null;
  status: string;
  detail?: string | null;
  progress?: RequestProgress | null;
  userName: string;
  createdAt: string;
}

export const musicStatusLabel: Record<string, string> = {
  pending: 'Waiting for approval',
  approved: 'Approved',
  searching: 'Looking for it',
  sent: 'Downloading',
  available: 'In your library',
  declined: 'Declined',
  failed: "Couldn't find it",
};

export const useMusicSearch = (q: string, enabled: boolean) =>
  useQuery({
    queryKey: ['requests', 'music', 'search', q],
    queryFn: ({ signal }) => api.get<{ artists: MusicArtist[]; albums: MusicAlbum[] }>('/music/catalog/search', { q }, signal),
    enabled: enabled && q.length > 1,
    placeholderData: keepPreviousData,
    staleTime: 60_000,
  });

export const useArtistAlbums = (mbid: string | null) =>
  useQuery({
    queryKey: ['requests', 'music', 'artist', mbid],
    queryFn: ({ signal }) => api.get<{ albums: MusicAlbum[]; requested?: string | null }>(`/music/catalog/artists/${mbid}/albums`, undefined, signal),
    enabled: !!mbid,
    staleTime: 60_000,
  });

export const useMusicRequests = (scope: 'mine' | 'all' = 'mine') =>
  useQuery<{ requests: MusicRequest[]; canManage: boolean }>({
    refetchInterval: (q) => (isMoving(q.state.data?.requests) ? MOVING_REFRESH_MS : false),
    queryKey: ['requests', 'music', 'list', scope],
    queryFn: ({ signal }) => api.get<{ requests: MusicRequest[]; canManage: boolean }>('/music/requests', scope === 'all' ? { scope } : undefined, signal),
  });

export function useRequestMusic() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { kind: 'album' | 'artist' | 'track'; mbid: string; watch?: boolean }) => api.post<{ id: string; status: string; title: string; albums?: number }>('/music/requests', b),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests', 'music'] }),
  });
}

export function useMusicRequestAction() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, action }: { id: string; action: 'approve' | 'decline' | 'remove' }) =>
      action === 'remove' ? api.del(`/music/requests/${id}`) : api.post(`/music/requests/${id}/${action}`),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests', 'music'] }),
  });
}

// ---- books (audiobooks and e-books) ----

export type BookKind = 'audiobook' | 'ebook';

export interface BookHit {
  work: string;
  title: string;
  author?: string | null;
  year?: number | null;
  cover?: string | null;
  inLibrary: boolean;
  requested?: string | null;
}

export interface BookRequest {
  id: string;
  kind: BookKind;
  work: string;
  title: string;
  author?: string | null;
  year?: number | null;
  cover?: string | null;
  status: string;
  detail?: string | null;
  progress?: RequestProgress | null;
  userName: string;
  createdAt: string;
}

export const useBookSearch = (q: string, kind: BookKind) =>
  useQuery({
    queryKey: ['requests', 'books', 'search', kind, q],
    queryFn: ({ signal }) => api.get<{ books: BookHit[] }>('/books/catalog/search', { q, kind }, signal),
    enabled: q.length > 1,
    placeholderData: keepPreviousData,
    staleTime: 60_000,
  });

export const useBookRequests = (scope: 'mine' | 'all' = 'mine') =>
  useQuery<{ requests: BookRequest[]; canManage: boolean }>({
    refetchInterval: (q) => (isMoving(q.state.data?.requests) ? MOVING_REFRESH_MS : false),
    queryKey: ['requests', 'books', 'list', scope],
    queryFn: ({ signal }) => api.get<{ requests: BookRequest[]; canManage: boolean }>('/books/requests', scope === 'all' ? { scope } : undefined, signal),
  });

export function useRequestBook() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { kind: BookKind; work: string }) => api.post<{ id: string; status: string; title: string }>('/books/requests', b),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests', 'books'] }),
  });
}

export function useBookRequestAction() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, action }: { id: string; action: 'approve' | 'decline' | 'remove' }) =>
      action === 'remove' ? api.del(`/books/requests/${id}`) : api.post(`/books/requests/${id}/${action}`),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['requests', 'books'] }),
  });
}
