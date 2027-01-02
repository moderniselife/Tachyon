import { keepPreviousData, useMutation, useQuery } from '@tanstack/react-query';
import { api } from './client';

export interface SubtitlesStatus {
  enabled: boolean;
}

/** One subtitle result for a title (`GET /titles/{id}/subtitles/search`). */
export interface SubtitleHit {
  osFileId: number;
  language: string;
  release: string;
  downloads: number;
  hearingImpaired: boolean;
  machineTranslated: boolean;
  aiTranslated: boolean;
  trusted: boolean;
  fps: number | null;
  /** "OpenSubtitles", "SubDL", "Gestdown" or "SubSource"; absent from older servers. */
  provider?: string;
}

export interface SubtitleDownload {
  saved: boolean;
  remaining: number | null;
  resetTime: string | null;
}

/** One of the other providers; keys are write-only. */
export interface SubtitleProvider {
  enabled: boolean;
  hasKey?: boolean;
}

/** `GET /admin/subtitles/config`; the keys and password are write-only. */
export interface SubtitlesConfig {
  enabled: boolean;
  hasKey: boolean;
  username: string;
  hasPassword: boolean;
  subdl?: SubtitleProvider;
  gestdown?: SubtitleProvider;
  subsource?: SubtitleProvider;
}

export interface SubtitlesConfigInput {
  enabled?: boolean;
  apiKey?: string;
  username?: string;
  password?: string;
  subdl?: { enabled?: boolean; apiKey?: string };
  gestdown?: { enabled?: boolean };
  subsource?: { enabled?: boolean; apiKey?: string };
}

export interface SubtitlesTest {
  ok: boolean;
  account?: boolean;
  remaining?: number | null;
  error?: string;
}

export const useSubtitlesStatus = () =>
  useQuery({ queryKey: ['subtitles', 'status'], queryFn: ({ signal }) => api.get<SubtitlesStatus>('/subtitles/status', undefined, signal), staleTime: 60_000, retry: false });

/** Results for one language (a language code such as `en`, or several comma-separated). */
export const useSubtitleSearch = (titleId: string, lang: string, enabled: boolean) =>
  useQuery({
    queryKey: ['subtitles', 'search', titleId, lang],
    queryFn: ({ signal }) => api.get<{ items: SubtitleHit[] }>(`/titles/${titleId}/subtitles/search`, { lang }, signal),
    enabled: enabled && !!titleId && !!lang,
    placeholderData: keepPreviousData,
    staleTime: 5 * 60_000,
    retry: false,
  });

/** Save a result as a subtitle track of the file being played (`fileId` defaults to the best copy). */
export function useDownloadSubtitle(titleId: string) {
  return useMutation({
    mutationFn: (b: { osFileId: number; language: string; fileId?: string }) => api.post<SubtitleDownload>(`/titles/${titleId}/subtitles/download`, b),
  });
}
