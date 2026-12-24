import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { PlaySubtitle, TitleCard } from './types';
import type { AiRules, Language } from '../lib/ai';

export interface AiStatus {
  enabled: boolean;
  features: { subtitles?: boolean; translation?: boolean; search?: boolean; recap?: boolean; dubbing?: boolean };
  languages: Language[];
}

/** Which AI features are on for this server; never an error (older servers answer 404). */
export const useAiStatus = () =>
  useQuery({
    queryKey: ['ai', 'status'],
    queryFn: ({ signal }) => api.get<AiStatus>('/ai/status', undefined, signal).catch((): AiStatus => ({ enabled: false, features: {}, languages: [] })),
    staleTime: 60_000,
  });

export interface AiSearchResult {
  mode: 'ai' | 'text';
  fallback?: boolean;
  reason?: string;
  rules?: AiRules;
  explanation?: string;
  items: TitleCard[];
}

/** Natural-language search ("90s heist films we haven't seen"). */
export function useAiSearch(q: string, enabled: boolean) {
  const query = q.trim();
  return useQuery({
    queryKey: ['ai', 'search', query],
    queryFn: () => api.post<AiSearchResult>('/ai/search', { query }),
    enabled: enabled && query.length > 0,
    staleTime: 5 * 60_000,
    retry: false,
  });
}

export interface Recap {
  available: boolean;
  text?: string;
  cached?: boolean;
  reason?: string;
}

/** The spoiler-free "previously on" of an episode, from what this profile has watched. */
export const useRecap = (id: string | undefined, enabled: boolean) =>
  useQuery({
    queryKey: ['ai', 'recap', id],
    queryFn: ({ signal }) => api.get<Recap>(`/titles/${id}/recap`, undefined, signal),
    enabled: enabled && !!id,
    staleTime: 10 * 60_000,
    retry: false,
  });

export interface Preferences {
  subtitleLanguage: string | null;
  /** Subtitles on for everything in subtitleLanguage, fetched from OpenSubtitles when a file has none. */
  autoSubtitles?: boolean;
  /** Grown-ups only: children's titles in the history don't count and none are suggested. */
  noKids?: boolean;
  /** The language this profile's films are dubbed into by AI ("ar-EG"), null for the original sound. */
  dubLanguage?: string | null;
  /** How the dub is mixed: voices over the original sound ("duck") or voices only. */
  dubMix?: 'duck' | 'voice';
}

export const usePreferences = () =>
  useQuery({ queryKey: ['preferences'], queryFn: ({ signal }) => api.get<Preferences>('/preferences', undefined, signal), staleTime: 60_000 });

export function useSetSubtitleLanguage() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (subtitleLanguage: string | null) => api.put<Preferences>('/preferences', { subtitleLanguage }),
    onSuccess: (r) => qc.setQueryData(['preferences'], r),
  });
}

export function useSetAutoSubtitles() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (autoSubtitles: boolean) => api.put<Preferences>('/preferences', { autoSubtitles }),
    onSuccess: (r) => qc.setQueryData(['preferences'], r),
  });
}

export function useSetNoKids() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (noKids: boolean) => api.put<Preferences>('/preferences', { noKids }),
    onSuccess: (r) => {
      qc.setQueryData(['preferences'], r);
      void qc.invalidateQueries({ queryKey: ['home'] });
      void qc.invalidateQueries({ queryKey: ['discover'] });
    },
  });
}

/** Start (or find the cached) AI translation of a subtitle track of a play session. */
export const translateSubtitle = (session: string, from: number, language: string) =>
  api.post<PlaySubtitle>('/ai/subtitles/translate', { session, from, language });
