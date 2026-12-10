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

// ---- hiding titles that aren't in the owner's languages --------------------------------------

export type AnimeRule = 'any' | 'only';
export type LibraryMode = 'default' | 'exempt' | 'custom';
export type WhenReplaced = 'keep' | 'remove';

export interface LibraryRule {
  mode: LibraryMode;
  languages: string[];
}

/** The signals a verdict can come from, most trusted first. */
export type LangSource = 'audio' | 'release' | 'folder' | 'tmdb' | 'country' | 'season' | 'show';
/** Why a title is still undecided. */
export type UnknownReason = 'noSignal' | 'unlabelledTracks' | 'multiUnproven' | 'dubbedUnnamed' | 'mixedLanguages';

export interface HidingCounts {
  episodes: number;
  films: number;
  shows: number;
  unknown: number;
  exempt: number;
  /** Movies and episodes still waiting to be judged. */
  pending: number;
  /** The undecided titles by reason. */
  unknownReasons: Record<UnknownReason, number>;
  /** Decided titles by the signal that decided them. */
  sources: Partial<Record<LangSource, number>>;
}

export interface HidingConfig {
  enabled: boolean;
  preferred: string[];
  anime: AnimeRule;
  animeLanguages: string[];
  libraries: Record<string, LibraryRule>;
  whenReplaced: WhenReplaced;
  autoRequestEnglish: boolean;
  autoRequestsPerHour: number;
  autoRequestsLastHour: number;
  /** Requests are fulfilled natively (automatic English requests need it). */
  requestsNative: boolean;
  languages: { code: string; name: string }[];
  libraryList: { id: string; name: string; kind: string }[];
  counts: HidingCounts;
}

export interface HiddenTitle {
  id: string;
  kind: 'movie' | 'show';
  title: string;
  year: number | null;
  tmdbId: number | null;
  found: { code: string; name: string }[];
  summary: string;
  kept: boolean;
  exempt: boolean;
  hiddenEpisodes: number;
  /** The signal that decided (for a show, the most common one among its hidden episodes). */
  source: LangSource | null;
  /** An English request for it is already open. */
  requested: boolean;
}

export interface LanguageGroup {
  /** ISO 639-1 ("" when the language isn't known). */
  code: string;
  name: string;
  titles: number;
  movies: number;
  episodes: number;
  /** Titles a "Request all" would ask for now. */
  requestable: number;
  requested: number;
  noTmdb: number;
}

export interface UnknownTitle {
  id: string;
  kind: 'movie' | 'show';
  title: string;
  year: number | null;
  unknownEpisodes?: number;
  reason?: UnknownReason | null;
}

export interface HidingTitles {
  hidden: HiddenTitle[];
  exempt: HiddenTitle[];
  unknown: UnknownTitle[];
  counts: HidingCounts;
}

export type HidingAction = 'request' | 'keep' | 'unkeep' | 'exempt' | 'unexempt';

/** "312 episodes hidden, 41 films hidden" (zero parts are left out; nothing hidden says so). */
export function hiddenSummary(c: Pick<HidingCounts, 'episodes' | 'films' | 'shows'>): string {
  const part = (n: number, one: string, many: string) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many} hidden`;
  const parts = [c.episodes > 0 ? part(c.episodes, 'episode', 'episodes') : '', c.films > 0 ? part(c.films, 'film', 'films') : '', c.shows > 0 ? part(c.shows, 'show', 'shows') : ''].filter(Boolean);
  return parts.length ? parts.join(', ') : 'Nothing is hidden';
}

export const SOURCE_LABEL: Record<LangSource, string> = {
  audio: 'Audio tracks',
  release: 'Release name',
  folder: 'Folder name',
  tmdb: 'TMDB original language',
  country: 'TMDB origin country',
  season: 'Rest of the season',
  show: 'Rest of the show',
};

export const REASON_LABEL: Record<UnknownReason, string> = {
  noSignal: 'never probed, no tag in the name, no language from TMDB',
  unlabelledTracks: 'audio tracks have no language and nothing else says',
  multiUnproven: 'MULTi release of a foreign title, English not proven',
  dubbedUnnamed: 'DUBBED, but not into which language',
  mixedLanguages: 'the title speaks several languages',
};

/** "98,000 never probed, no tag ..., 1,200 DUBBED ..." for the undecided titles (zero parts left out). */
export function unknownBreakdown(c: Pick<HidingCounts, 'unknownReasons'>): string[] {
  return (Object.keys(REASON_LABEL) as UnknownReason[]).filter((r) => (c.unknownReasons?.[r] ?? 0) > 0).map((r) => `${c.unknownReasons[r].toLocaleString('en-US')} ${REASON_LABEL[r]}`);
}

/** "Decided from: 12,000 from audio tracks, ..." (most trusted first, zero parts left out). */
export function sourceBreakdown(c: Pick<HidingCounts, 'sources'>): string[] {
  return (Object.keys(SOURCE_LABEL) as LangSource[]).filter((r) => (c.sources?.[r] ?? 0) > 0).map((r) => `${(c.sources[r] ?? 0).toLocaleString('en-US')} by ${SOURCE_LABEL[r].toLowerCase()}`);
}

/** What the "Request all in <language>" confirmation says. */
export function requestAllConfirm(g: Pick<LanguageGroup, 'name' | 'requestable' | 'episodes'>): string {
  const n = g.requestable;
  return `Request the English version of ${n.toLocaleString('en-US')} ${n === 1 ? 'title' : 'titles'} that are in ${g.name}? Each becomes an approved request that is searched for English audio.`;
}

/** Adds or removes a language code, keeping the list in the order picked and never empty-duplicating. */
export function toggleCode(list: string[], code: string, on: boolean): string[] {
  const rest = list.filter((c) => c !== code);
  return on ? [...rest, code] : rest;
}

/** A library's rule from the saved ones; libraries without one follow the global rule. */
export function ruleFor(libraries: Record<string, LibraryRule>, id: string): LibraryRule {
  return libraries[id] ?? { mode: 'default', languages: [] };
}

/** Changes one library's mode; `custom` starts from the preferred languages. Default rules aren't kept. */
export function setLibraryMode(libraries: Record<string, LibraryRule>, id: string, mode: LibraryMode, preferred: string[]): Record<string, LibraryRule> {
  const next = { ...libraries };
  if (mode === 'default') delete next[id];
  else next[id] = { mode, languages: mode === 'custom' ? (next[id]?.languages.length ? next[id].languages : preferred) : [] };
  return next;
}

/** Whether the form differs from what is saved, and is valid to save. */
export function hidingDraftState(saved: HidingConfig, d: Pick<HidingConfig, 'enabled' | 'anime' | 'animeLanguages' | 'libraries' | 'whenReplaced'>): { dirty: boolean; valid: boolean; problem: string | null } {
  const customEmpty = Object.values(d.libraries).some((r) => r.mode === 'custom' && r.languages.length === 0);
  let problem: string | null = null;
  if (d.anime === 'only' && d.animeLanguages.length === 0) problem = 'Pick at least one language for anime.';
  else if (customEmpty) problem = 'A library with its own languages needs at least one.';
  const same = JSON.stringify([saved.enabled, saved.anime, saved.animeLanguages, saved.libraries, saved.whenReplaced]) === JSON.stringify([d.enabled, d.anime, d.animeLanguages, d.libraries, d.whenReplaced]);
  return { dirty: !same, valid: problem === null, problem };
}

/** Request English is for what has a TMDB match; the rest can only be kept or marked fine. */
export function canRequest(t: Pick<HiddenTitle, 'tmdbId'>): boolean {
  return t.tmdbId !== null;
}

const HKEY = ['admin', 'language-hiding'];

export const useHidingLanguages = () => useQuery({ queryKey: [...HKEY, 'by-language'], queryFn: ({ signal }) => api.get<{ languages: LanguageGroup[] }>('/admin/language-hiding/by-language', undefined, signal), refetchInterval: 15_000 });
export const useRequestAll = () =>
  useAct((language: string) => api.post<{ requested: number; counts: HidingCounts }>('/admin/language-hiding/request-all', { language }), [HKEY, ['requests']], (r) => (r.requested === 0 ? 'Nothing to request.' : `Requested ${r.requested.toLocaleString('en-US')} ${r.requested === 1 ? 'title' : 'titles'} in English.`));

export const useHidingConfig = () => useQuery({ queryKey: [...HKEY, 'config'], queryFn: ({ signal }) => api.get<HidingConfig>('/admin/language-hiding', undefined, signal), refetchInterval: (q) => ((q.state.data?.counts.pending ?? 0) > 0 ? 3000 : false) });
export const useHidingTitles = () => useQuery({ queryKey: [...HKEY, 'titles'], queryFn: ({ signal }) => api.get<HidingTitles>('/admin/language-hiding/titles', undefined, signal), refetchInterval: 15_000 });
export const useSaveHiding = () =>
  useAct((b: Partial<Pick<HidingConfig, 'enabled' | 'preferred' | 'anime' | 'animeLanguages' | 'libraries' | 'whenReplaced' | 'autoRequestEnglish' | 'autoRequestsPerHour'>>) => api.put<HidingConfig>('/admin/language-hiding', b), [HKEY, KEY, ['libraries'], ['home']], (r, v) => (v.enabled === undefined || v.enabled === r.enabled ? (v.enabled === undefined ? 'Language settings saved.' : r.enabled ? 'Hiding is on. Checking your library…' : 'Hiding is off.') : 'Saved.'));
export const useRecheckHiding = () => useAct(() => api.post<{ counts: HidingCounts }>('/admin/language-hiding/recheck', {}), [HKEY], 'Checking every title again…');
export const useHidingAction = () =>
  useAct(({ id, action }: { id: string; action: HidingAction }) => api.post<{ counts: HidingCounts }>(`/admin/language-hiding/title/${id}/${action}`, {}), [HKEY, ['libraries'], ['home']], (_r, v) =>
    v.action === 'request' ? 'Requested in English.' : v.action === 'exempt' ? 'Marked as fine. It is shown again.' : v.action === 'unexempt' ? 'Hidden again.' : 'Updated.',
  );
