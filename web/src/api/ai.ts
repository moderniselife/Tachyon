import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { PlaySubtitle, TitleCard } from './types';
import type { AiRules, Language } from '../lib/ai';

export interface AiStatus {
  enabled: boolean;
  features: { subtitles?: boolean; translation?: boolean; search?: boolean; recap?: boolean };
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

export const usePreferences = () =>
  useQuery({ queryKey: ['preferences'], queryFn: ({ signal }) => api.get<{ subtitleLanguage: string | null }>('/preferences', undefined, signal), staleTime: 60_000 });

export function useSetSubtitleLanguage() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (subtitleLanguage: string | null) => api.put<{ subtitleLanguage: string | null }>('/preferences', { subtitleLanguage }),
    onSuccess: (r) => qc.setQueryData(['preferences'], r),
  });
}

/** Start (or find the cached) AI translation of a subtitle track of a play session. */
export const translateSubtitle = (session: string, from: number, language: string) =>
  api.post<PlaySubtitle>('/ai/subtitles/translate', { session, from, language });
