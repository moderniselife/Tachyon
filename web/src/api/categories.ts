import { keepPreviousData, useInfiniteQuery, useMutation, useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { ChartItem } from './charts';
import type { RequestSuggestion } from './taste';
import type { Art as ArtT, TitleCard } from './types';

// Categories (docs/api.md "Categories and New & Hot"): the sheet, a page per category, the extra
// things Home sends about its rows, and New & Hot's For you.

export type CategoryKind = 'all' | 'shows' | 'movies';
/** Several categories: a title in every one, or in at least one. */
export type CategoryMatch = 'all' | 'any';
export type CategorySort = 'best' | 'newest' | 'added' | 'name';

export interface CategoryRef {
  id: string;
  name: string;
  count: number;
  /** There may be sub-categories to drill into. */
  hasChildren?: boolean;
}

/** One node of the category tree (`GET /categories/tree`). Ids are dotted paths: `thrillers.kw-heist`. */
export interface TreeNode extends CategoryRef {
  /** What it sits under, outermost first (search results). */
  path?: string[];
  hidden?: boolean;
  /** Something above it is hidden, so it is too. */
  hiddenAbove?: boolean;
}

export interface TreeLevel {
  /** What was asked for: the group or node, with its breadcrumb. */
  parent?: { id: string; name: string; count?: number; hidden?: boolean; hiddenAbove?: boolean; path?: { id: string; name: string }[] };
  items: TreeNode[];
  nextCursor?: string | null;
}

/** The children of a group (`genres`, `topics`, `decades`...) or of a node, a page at a time. */
export const useTreeLevel = (parent: string | null, kind: CategoryKind) =>
  useInfiniteQuery({
    queryKey: ['category-tree', parent, kind],
    queryFn: ({ pageParam, signal }) =>
      api.get<TreeLevel>('/categories/tree', { parent: parent ?? undefined, kind, cursor: pageParam ?? undefined, limit: 60 }, signal),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.nextCursor ?? null,
    enabled: parent !== null,
    staleTime: 5 * 60_000,
  });

/** Names across every level that contain the text. */
export const useTreeSearch = (q: string, kind: CategoryKind) =>
  useQuery({
    queryKey: ['category-tree-search', q, kind],
    queryFn: ({ signal }) => api.get<TreeLevel>('/categories/tree', { q, kind, limit: 40 }, signal),
    enabled: q.trim().length >= 2,
    staleTime: 60_000,
    placeholderData: keepPreviousData,
  });

/** What the chips under the Categories button call each picked id (the names aren't in the address). */
export function useCategoryNames(ids: string[]): Record<string, string> {
  const results = useQueries({
    queries: ids.map((id) => ({
      queryKey: ['category-tree-name', id],
      queryFn: ({ signal }: { signal: AbortSignal }) => api.get<TreeLevel>('/categories/tree', { parent: id, limit: 1 }, signal),
      staleTime: 30 * 60_000,
    })),
  });
  const out: Record<string, string> = {};
  ids.forEach((id, i) => {
    const p = results[i]?.data?.parent;
    if (p) out[id] = [...(p.path ?? []).map((x) => x.name), p.name].join(' › ');
  });
  return out;
}

export interface CategoryGroup {
  id: string;
  name: string;
  items: CategoryRef[];
}

export interface CategoryPage {
  id: string;
  name: string;
  description: string;
  libraryCount: number;
  requestCount?: number | null;
  /** The category is one kind only: no All / Shows / Movies switch. */
  only?: 'shows' | 'movies';
  narrow: CategoryRef[];
  items: TitleCard[];
  nextCursor: string | null;
  toRequest?: RequestSuggestion[];
}

/** What Home says about one of its rows (`about[row.id]`). */
export interface RowAbout {
  subtitle?: string;
  category?: string;
  /** Card id → a short label ("84 min", "New episodes"). */
  tags?: Record<string, string>;
  /** Shown after the third card, marked Request. */
  requests?: RequestSuggestion[];
}

export interface MoodTile {
  category: string;
  name: string;
  color: string;
  art?: ArtT | null;
}

export interface Moods {
  after: string;
  title: string;
  tiles: MoodTile[];
}

export interface Band {
  after: string;
  eyebrow: string;
  title: string;
  subtitle: string;
  category: string;
  backdrop?: string | null;
  items: TitleCard[];
  details: Record<string, string>;
}

export const categoryHref = (id: string) => `/category/${encodeURIComponent(id)}`;

export const useCategories = (kind: CategoryKind, enabled = true) =>
  useQuery({
    queryKey: ['categories', kind],
    queryFn: ({ signal }) => api.get<{ groups: CategoryGroup[] }>('/categories', { kind }, signal),
    enabled,
    staleTime: 5 * 60_000,
    placeholderData: keepPreviousData,
  });

/** A category a profile may hide (Settings > Hide categories). */
export interface HideRow {
  id: string;
  name: string;
  group: string;
  hidden: boolean;
}

export const useHideList = () =>
  useQuery({
    queryKey: ['categories-hidden'],
    queryFn: ({ signal }) => api.get<{ categories: HideRow[] }>('/categories/hidden', undefined, signal),
  });

/** Replace the hide list. Home, the libraries, search and the sheet all change, so every list is read again. */
export function useSetHiddenCategories() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (ids: string[]) => api.put<{ categories: HideRow[] }>('/categories/hidden', { ids }),
    onSuccess: (data) => {
      qc.setQueryData(['categories-hidden'], data);
      void qc.invalidateQueries({ predicate: (q) => q.queryKey[0] !== 'categories-hidden' });
    },
  });
}

/** The categories worth a pill on a Films, Shows or Search screen: genres, moods and where it's from. */
export const PILL_GROUPS = ['genres', 'moods', 'madeIn'];

export function pillsOf(groups: CategoryGroup[] | undefined): CategoryRef[] {
  return (groups ?? []).filter((g) => PILL_GROUPS.includes(g.id)).flatMap((g) => g.items);
}

/** Add or take away one id from a multi-select. */
export function toggled(list: string[], id: string): string[] {
  return list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
}

export const useCategoryPage = (id: string, kind: CategoryKind, withChip: string | null, sort: CategorySort) =>
  useInfiniteQuery({
    queryKey: ['category', id, kind, withChip ?? '', sort],
    queryFn: ({ pageParam, signal }) =>
      // the first page is a screenful; "Show all" brings the rest 200 at a time
      api.get<CategoryPage>(`/categories/${encodeURIComponent(id)}`, { kind, with: withChip ?? undefined, sort, limit: pageParam ? 200 : 24, cursor: pageParam ?? undefined }, signal),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.nextCursor,
    placeholderData: keepPreviousData,
  });

// ---- New & Hot: For you ----

export interface Coming {
  /** YYYY-MM-DD. */
  date: string;
  title: string;
  reason: string;
  tags: string;
  backdrop: string | null;
  titleId?: string;
  mediaType: 'movie' | 'tv';
  tmdbId: number | null;
  action: 'remind' | 'listed' | 'request' | 'requested' | 'none';
}

export interface TopEntry {
  rank: number;
  item: ChartItem;
  status: 'library' | 'requested' | 'none';
  detail: string;
}

export interface NewHotForYou {
  region: string;
  regionName: string;
  chips: { id: string; name: string }[];
  chip: string;
  coming: Coming[];
  /** "Coming this week", "Coming up for you" (a month ahead when this week has little) or "Coming soon". */
  comingTitle?: string;
  comingSubtitle?: string;
  top?: { title: string; subtitle: string; items: TopEntry[] };
  watching: { card: TitleCard; people: number }[];
  arrived: { card: TitleCard; tag: string }[];
}

export const useNewHot = (chip: string, region: string | undefined, days: number, enabled = true) =>
  useQuery({
    queryKey: ['new-hot', chip, region ?? '', days],
    queryFn: ({ signal }) => api.get<NewHotForYou>('/new-hot', { chip, region, days }, signal),
    enabled,
    placeholderData: keepPreviousData,
  });

/** "THU" and "18" for a YYYY-MM-DD date, in the viewer's language. */
export function dayParts(date: string): { dow: string; day: string } {
  const [y, m, d] = date.split('-').map(Number);
  const at = new Date(y, (m ?? 1) - 1, d ?? 1);
  return { dow: at.toLocaleDateString(undefined, { weekday: 'short' }).toUpperCase().replace('.', ''), day: String(at.getDate()) };
}

/** The line under a category's name: "Crews and vaults. 6,311 in your library, 7,122 more you can ask for." */
export function pageLine(p: { description: string; libraryCount: number; requestCount?: number | null; toRequest?: unknown[] | null }) {
  const asks = p.requestCount ?? 0;
  const more = asks > 0 && (p.toRequest?.length ?? 0) > 0 ? `, ${asks.toLocaleString('en-US')} more you can ask for` : '';
  return `${p.description} ${p.libraryCount.toLocaleString('en-US')} in your library${more}.`.trim();
}
