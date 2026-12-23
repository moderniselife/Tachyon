import { useQuery } from '@tanstack/react-query';
import { api, ApiError } from '../api/client';
import { useAct } from './api';

/** The fields an admin can edit and lock (the same names as the server's `locks::FIELDS`). */
export type EditField =
  | 'title' | 'sortTitle' | 'originalTitle' | 'year' | 'overview' | 'tagline' | 'genres' | 'contentRating' | 'studios'
  | 'poster' | 'backdrop' | 'logo' | 'tmdbId' | 'imdbId' | 'tvdbId';

export const FIELD_LABELS: Record<EditField, string> = {
  title: 'Title',
  sortTitle: 'Sort title',
  originalTitle: 'Original title',
  year: 'Year',
  overview: 'Overview',
  tagline: 'Tagline',
  genres: 'Genres',
  contentRating: 'Age rating',
  studios: 'Studios',
  poster: 'Poster',
  backdrop: 'Backdrop',
  logo: 'Logo',
  tmdbId: 'TMDB id',
  imdbId: 'IMDb id',
  tvdbId: 'TVDB id',
};

export type MatchReason = 'unmatched' | 'low-confidence';

export interface MatchState {
  matched: boolean;
  /** `auto`, `manual` or null (matched by an id from Plex or an NFO). */
  source: string | null;
  confidence: number | null;
  needsReview: boolean;
  reason: MatchReason | null;
  /** Some fields came from a `.nfo` file. */
  nfo: boolean;
}

/** What `GET /admin/titles/{id}/edit` returns. */
export interface EditView {
  id: string;
  kind: 'movie' | 'show' | 'season' | 'episode';
  title: string;
  sortTitle: string;
  originalTitle: string | null;
  year: number | null;
  overview: string | null;
  tagline: string | null;
  genres: string[];
  contentRating: string | null;
  studios: string[];
  poster: string | null;
  backdrop: string | null;
  logo: string | null;
  tmdbId: number | null;
  imdbId: string | null;
  tvdbId: number | null;
  lockedFields: EditField[];
  match: MatchState;
  files: number;
  /** A TMDB key is set up: searching and artwork choice work. */
  tmdbConfigured: boolean;
}

export interface MatchCandidate {
  tmdbId: number;
  title: string;
  year: number | null;
  overview: string | null;
  poster: string | null;
}

export interface MatchSearch {
  query: string;
  year: number | null;
  kind: 'movie' | 'show';
  results: MatchCandidate[];
}

export interface ImageChoice {
  path: string;
  thumb: string;
  width: number;
}
export interface ImageChoices {
  posters: ImageChoice[];
  backdrops: ImageChoice[];
  logos: ImageChoice[];
}

export interface ReviewItem {
  titleId: string;
  kind: 'movie' | 'show';
  title: string;
  year: number | null;
  reason: MatchReason;
  confidence: number | null;
  tmdbId: number | null;
  poster: string | null;
  files: number;
  path: string | null;
  /** What the AI match assistant made of it, when it looked: its guess and why it did not apply it. */
  ai?: { guess: string | null; reason: string | null; confidence: number | null; tmdbId: number | null; at: string | null } | null;
}
export interface ReviewMatches {
  total: number;
  threshold: number;
  tmdbConfigured: boolean;
  items: ReviewItem[];
}

export type ArtSlot = 'poster' | 'backdrop' | 'logo';

// ---- pure helpers ----------------------------------------------------------------------

/** The editable values as a form holds them: text for everything. */
export interface EditDraft {
  title: string;
  sortTitle: string;
  originalTitle: string;
  year: string;
  overview: string;
  tagline: string;
  genres: string;
  contentRating: string;
  studios: string;
  tmdbId: string;
  imdbId: string;
  tvdbId: string;
}

export const splitList = (s: string): string[] => {
  const out: string[] = [];
  for (const part of s.split(/[,\n]/)) {
    const v = part.trim();
    if (v && !out.some((o) => o.toLowerCase() === v.toLowerCase())) out.push(v);
  }
  return out;
};

export function draftOf(v: EditView): EditDraft {
  return {
    title: v.title,
    sortTitle: v.sortTitle,
    originalTitle: v.originalTitle ?? '',
    year: v.year != null ? String(v.year) : '',
    overview: v.overview ?? '',
    tagline: v.tagline ?? '',
    genres: v.genres.join(', '),
    contentRating: v.contentRating ?? '',
    studios: v.studios.join(', '),
    tmdbId: v.tmdbId != null ? String(v.tmdbId) : '',
    imdbId: v.imdbId ?? '',
    tvdbId: v.tvdbId != null ? String(v.tvdbId) : '',
  };
}

const EDIT_TEXT = ['title', 'sortTitle', 'originalTitle', 'overview', 'tagline', 'contentRating', 'imdbId'] as const;

export type Patch = Partial<Record<EditField, string | number | string[] | null>>;

/** Only the fields that differ from what the server has, in the shape `PATCH /admin/titles/{id}` takes. */
export function diffPatch(v: EditView, d: EditDraft): Patch {
  const o = draftOf(v);
  const patch: Patch = {};
  for (const k of EDIT_TEXT) {
    if (d[k].trim() !== o[k].trim()) patch[k] = d[k].trim() || null;
  }
  if (d.year.trim() !== o.year.trim()) patch.year = d.year.trim() ? Number(d.year.trim()) : null;
  if (d.tvdbId.trim() !== o.tvdbId.trim()) patch.tvdbId = d.tvdbId.trim() ? Number(d.tvdbId.trim()) : null;
  if (d.tmdbId.trim() !== o.tmdbId.trim() && d.tmdbId.trim()) patch.tmdbId = Number(d.tmdbId.trim());
  for (const k of ['genres', 'studios'] as const) {
    if (JSON.stringify(splitList(d[k])) !== JSON.stringify(splitList(o[k]))) patch[k] = splitList(d[k]);
  }
  return patch;
}

/** The value of one field in a draft, in the shape the server takes. */
export function draftValue(d: EditDraft, f: EditField): string | number | string[] | null | undefined {
  switch (f) {
    case 'title': case 'sortTitle': case 'originalTitle': case 'overview': case 'tagline': case 'contentRating': case 'imdbId':
      return d[f].trim() || null;
    case 'year': return d.year.trim() ? Number(d.year.trim()) : null;
    case 'tvdbId': return d.tvdbId.trim() ? Number(d.tvdbId.trim()) : null;
    case 'tmdbId': return d.tmdbId.trim() ? Number(d.tmdbId.trim()) : undefined;
    case 'genres': return splitList(d.genres);
    case 'studios': return splitList(d.studios);
    default: return undefined;
  }
}

/** The fields a draft changes (artwork has its own dialog). */
export function changedFields(v: EditView, d: EditDraft): EditField[] {
  return Object.keys(diffPatch(v, d)) as EditField[];
}

/**
 * What saving does: `patch` sets and locks the changed fields plus any the admin newly locked;
 * `unlock` then releases fields the admin switched the lock off on (locked before, or changed but
 * kept unlocked).
 */
export function planSave(v: EditView, d: EditDraft, lock: Partial<Record<EditField, boolean>>): { patch: Patch; unlock: EditField[] } {
  const patch = diffPatch(v, d);
  const was = new Set(v.lockedFields);
  const unlock: EditField[] = [];
  for (const f of editableFields(v.kind)) {
    if (f === 'poster' || f === 'backdrop' || f === 'logo') continue;
    const changed = f in patch;
    const want = lock[f] ?? (was.has(f) || changed);
    if (want && !was.has(f) && !changed) {
      const val = draftValue(d, f);
      if (val !== undefined) patch[f] = val;
    }
    if (!want && (was.has(f) || changed)) unlock.push(f);
  }
  return { patch, unlock };
}

/** Problems with a draft the server would also refuse, so the form can say so first. */
export function draftErrors(d: EditDraft, kind: EditView['kind']): Partial<Record<keyof EditDraft, string>> {
  const e: Partial<Record<keyof EditDraft, string>> = {};
  if (!d.title.trim()) e.title = 'A title is required.';
  if (d.year.trim()) {
    const y = Number(d.year.trim());
    if (!Number.isInteger(y) || y < 1850 || y > 2200) e.year = 'Use a year between 1850 and 2200.';
  }
  if (d.imdbId.trim() && !/^tt\d{7,}$/.test(d.imdbId.trim())) e.imdbId = 'Looks like tt0133093.';
  for (const k of ['tmdbId', 'tvdbId'] as const) {
    if (d[k].trim() && !/^[1-9]\d*$/.test(d[k].trim())) e[k] = 'Use a whole number.';
  }
  void kind;
  return e;
}

/** Which fields a title of this kind can edit (episodes and seasons have only a few). */
export function editableFields(kind: EditView['kind']): EditField[] {
  if (kind === 'movie' || kind === 'show') return Object.keys(FIELD_LABELS) as EditField[];
  return ['title', 'overview', 'poster'];
}

export function reasonLabel(r: MatchReason, confidence: number | null): string {
  if (r === 'unmatched') return 'No match found';
  return confidence != null ? `Unsure match (${Math.round(confidence * 100)}%)` : 'Unsure match';
}

/** The title another TMDB match clashes with: the server names it in `error.data` (and the message). */
export function duplicateOf(e: unknown): string | null {
  if (!(e instanceof ApiError) || e.code !== 'duplicate_match') return null;
  const id = (e.data as { titleId?: unknown } | undefined)?.titleId;
  return typeof id === 'string' ? id : null;
}

// ---- hooks -----------------------------------------------------------------------------

const editKey = (id: string) => ['admin', 'edit', id] as const;
const reviewKey = ['admin', 'review-matches'] as const;
const touched = [['title'], ['children'], ['titles'], ['home'], ['search'], ['admin', 'edit'], ['admin', 'review-matches'], ['admin', 'duplicates']];

export const useEditView = (id: string, enabled = true) =>
  useQuery({ queryKey: editKey(id), queryFn: ({ signal }) => api.get<EditView>(`/admin/titles/${id}/edit`, undefined, signal), enabled, staleTime: 0 });

export const useSaveEdit = (id: string) => useAct((patch: Patch) => api.patch<EditView>(`/admin/titles/${id}`, patch), touched, 'Saved. Edited fields are locked.');
export const useUnlock = (id: string) => useAct((fields: (EditField | 'all')[]) => api.post<EditView>(`/admin/titles/${id}/unlock`, { fields }), touched, (_r, v) => (v.includes('all') ? 'Everything is unlocked.' : 'Unlocked.'));

export function useMatchSearch(id: string, q: string, year: string, enabled: boolean) {
  return useQuery({
    queryKey: ['admin', 'match-search', id, q, year],
    queryFn: ({ signal }) => api.get<MatchSearch>(`/admin/titles/${id}/match/search`, { q, year: year.trim() || undefined }, signal),
    enabled,
    retry: false,
    staleTime: 60_000,
  });
}
export const useMatch = (id: string) => useAct((c: { tmdbId: number; kind: 'movie' | 'show' }) => api.post<EditView>(`/admin/titles/${id}/match`, c), touched, 'Matched. Metadata refreshed.');
export const useUnmatch = (id: string) => useAct(() => api.post<EditView>(`/admin/titles/${id}/unmatch`), touched, 'Match removed.');
export const useDismissMatch = () => useAct((id: string) => api.post<EditView>(`/admin/titles/${id}/match/dismiss`), touched, 'Kept as it is.');
export const useRereadNfo = (id: string) =>
  useAct(() => api.post<EditView & { nfoFound: boolean; nfoFields: string[] }>(`/admin/titles/${id}/nfo`), touched, (r) => (r.nfoFound ? `Read the NFO: ${r.nfoFields.length} fields set.` : 'No NFO file found next to the files.'));

export const useImages = (id: string, enabled: boolean) =>
  useQuery({ queryKey: ['admin', 'images', id], queryFn: ({ signal }) => api.get<ImageChoices>(`/admin/titles/${id}/images`, undefined, signal), enabled, retry: false, staleTime: 5 * 60_000 });
export const useChooseArtwork = (id: string) => useAct((c: { slot: ArtSlot; tmdbPath: string }) => api.post<EditView>(`/admin/titles/${id}/artwork`, c), touched, 'Artwork changed and locked.');
export const useUploadArtwork = (id: string) =>
  useAct(({ slot, file }: { slot: ArtSlot; file: File }) => {
    const form = new FormData();
    form.append('file', file);
    return api.upload<EditView>(`/admin/titles/${id}/artwork/upload?slot=${slot}`, form);
  }, touched, 'Image uploaded and locked.');

export const useMerge = (id: string) => useAct((into: string) => api.post<EditView>(`/admin/titles/${id}/merge`, { into }), touched, 'Merged.');
export const useSplit = () => useAct((fileId: string) => api.post<{ titleId: string; title: string }>(`/admin/files/${fileId}/split`, {}), touched, (r) => `Split out as “${r.title}”.`);

export const useReviewMatches = (offset = 0, limit = 50, refetchInterval?: number) =>
  useQuery({ refetchInterval, queryKey: [...reviewKey, offset, limit], queryFn: ({ signal }) => api.get<ReviewMatches>('/admin/review/matches', { offset, limit }, signal), staleTime: 5_000 });
