import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';
import { useAct } from './api';

export type ReplaceMode = 'off' | 'ask' | 'automatic';
export type ItemStatus = 'review' | 'open' | 'sent' | 'ignored' | 'closed';

export interface LanguagesConfig {
  preferred: string[];
  replace: ReplaceMode;
  keepOld: boolean;
  languages: { code: string; name: string }[];
}

export interface Proposed {
  label: string;
  title: string;
  size: number;
  seeders: number;
  indexer?: string | null;
}

export interface LanguageItem {
  id: string;
  titleId: string;
  title: string;
  year: number | null;
  kind: 'movie' | 'show';
  season: number | null;
  episodes: number[];
  whole: boolean;
  found: { code: string; name: string }[];
  summary: string;
  status: ItemStatus;
  manual: boolean;
  detail: string | null;
  proposal: Proposed[];
  updatedAt: string;
}

export interface LanguageList {
  items: LanguageItem[];
  counts: Record<ItemStatus, number>;
}

export interface TitleLanguage {
  flagged: boolean;
  found: string[];
  preferred: string[];
  lines: string[];
  items: LanguageItem[];
}

export const STATUS_LABEL: Record<ItemStatus, string> = {
  review: 'Needs review',
  open: 'Searching',
  sent: 'Downloading',
  ignored: 'Ignored',
  closed: 'Replaced',
};

/** "German audio · Find an English copy" style notice text. */
export function noticeText(t: Pick<TitleLanguage, 'found' | 'preferred'>, kind: string): { what: string; action: string } {
  const found = t.found.join(' and ') || 'Another language';
  const want = t.preferred[0] ?? 'English';
  return { what: kind === 'show' || kind === 'season' || kind === 'episode' ? `Some of these episodes are ${found} audio` : `This copy is ${found} audio`, action: `Find an ${want} copy` };
}

/** What the proposal comes to, for a row: "S02 · Show.S02.1080p… · 14.2 GB · 40 seeders". */
export function proposalText(p: Proposed): string {
  const gb = p.size >= 1e9 ? `${(p.size / 1e9).toFixed(1)} GB` : `${Math.round(p.size / 1e6)} MB`;
  return `${p.title} · ${gb} · ${p.seeders} seeder${p.seeders === 1 ? '' : 's'}`;
}

const KEY = ['admin', 'languages'];

export const useLanguageConfig = () => useQuery({ queryKey: [...KEY, 'config'], queryFn: ({ signal }) => api.get<LanguagesConfig>('/admin/languages/config', undefined, signal) });
export const useLanguageItems = () => useQuery({ queryKey: [...KEY, 'list'], queryFn: ({ signal }) => api.get<LanguageList>('/admin/languages', undefined, signal), refetchInterval: 8000 });
export const useTitleLanguage = (id: string, enabled: boolean) =>
  useQuery({ queryKey: [...KEY, 'title', id], queryFn: ({ signal }) => api.get<TitleLanguage>(`/admin/languages/title/${id}`, undefined, signal), enabled, staleTime: 30_000 });

export const useSaveLanguageConfig = () => useAct((b: Partial<Pick<LanguagesConfig, 'preferred' | 'replace' | 'keepOld'>>) => api.put<LanguagesConfig>('/admin/languages/config', b), [KEY], 'Language settings saved.');
export const useLanguageAction = () =>
  useAct(({ id, action }: { id: string; action: 'replace' | 'another' | 'ignore' | 'retry' }) => api.post<LanguageItem>(`/admin/languages/${id}/${action}`, {}), [KEY], (_r, v) => (v.action === 'replace' ? 'Sent to the download client.' : 'Updated.'));
export const useLanguageScan = () => useAct(() => api.post<{ found: number }>('/admin/languages/scan', {}), [KEY], (r) => (r.found === 0 ? 'No wrong-language copies found.' : `${r.found} to look at.`));
export const useFindEnglish = () => useAct((id: string) => api.post<{ created: number }>(`/admin/languages/title/${id}/find`, {}), [KEY], (r) => (r.created === 0 ? 'The audio looks fine.' : 'Added to Languages for review.'));
