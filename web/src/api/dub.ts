import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { Preferences } from './ai';

export type DubMix = 'duck' | 'voice';

export interface DubLanguages {
  enabled: boolean;
  languages: { code: string; name: string; voice?: string }[];
  mixes: { id: DubMix; name: string }[];
  preferred: { language: string | null; mix: DubMix };
  /** A children's profile on a server whose owner keeps dubbing from those. */
  kidsBlocked?: boolean;
}

export type DubState = 'off' | 'idle' | 'preparing' | 'ready' | 'stopped' | 'failed';

export interface DubStatus {
  state: DubState;
  leadSecs: number;
  etaSecs: number | null;
  error: string | null;
  language: string;
  mix: DubMix;
  /** Only in the answer to start: the language differs from the one the master playlist lists, load it again. */
  reloadPlaylist?: boolean;
}

const OFF: DubLanguages = { enabled: false, languages: [], mixes: [], preferred: { language: null, mix: 'duck' } };

/** What this profile can be dubbed into; "off" for older servers, a server without dubbing or a children's profile. */
export const useDubLanguages = (on: boolean) =>
  useQuery({
    queryKey: ['ai', 'dub', 'languages'],
    queryFn: ({ signal }) => api.get<DubLanguages>('/ai/dub/languages', undefined, signal).catch((): DubLanguages => OFF),
    enabled: on,
    staleTime: 60_000,
  });

export const startDub = (session: string, language: string, mix: DubMix, positionMs: number) =>
  api.post<DubStatus>('/ai/dub/start', { session, language, mix, positionMs });

export const getDubStatus = (session: string, signal?: AbortSignal) => api.get<DubStatus>(`/ai/dub/${session}/status`, undefined, signal);

/** Save the profile's default dub (language null: the original sound). */
export function useSetDub() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (b: { dubLanguage?: string | null; dubMix?: DubMix }) => api.put<Preferences>('/preferences', b),
    onSuccess: (r) => {
      qc.setQueryData(['preferences'], r);
      void qc.invalidateQueries({ queryKey: ['ai', 'dub', 'languages'] });
    },
  });
}
