import { ApiError } from '../api/client';
import type { PlaySubtitle } from '../api/types';
import type { SubtitleHit } from '../api/subtitles';

/** Languages offered by "Find subtitles…". */
export const SUBTITLE_LANGUAGES: { code: string; name: string }[] = [
  { code: 'en', name: 'English' },
  { code: 'es', name: 'Spanish' },
  { code: 'fr', name: 'French' },
  { code: 'de', name: 'German' },
  { code: 'it', name: 'Italian' },
  { code: 'pt', name: 'Portuguese' },
  { code: 'nl', name: 'Dutch' },
  { code: 'sv', name: 'Swedish' },
  { code: 'ru', name: 'Russian' },
  { code: 'ja', name: 'Japanese' },
  { code: 'ko', name: 'Korean' },
  { code: 'zh', name: 'Chinese' },
];

/** The language to search first: the profile's preferred subtitle language, else English. */
export function defaultSubtitleLanguage(preferred: string | null | undefined): string {
  const p = preferred?.trim().toLowerCase();
  return p ? p : 'en';
}

/** The language list, with `code` added first when it is not one of the usual ones. */
export function subtitleLanguageOptions(code: string): { code: string; name: string }[] {
  if (SUBTITLE_LANGUAGES.some((l) => l.code === code)) return SUBTITLE_LANGUAGES;
  return [{ code, name: code.toUpperCase() }, ...SUBTITLE_LANGUAGES];
}

export function subtitleLanguageName(code: string): string {
  return SUBTITLE_LANGUAGES.find((l) => l.code === code)?.name ?? code.toUpperCase();
}

export interface ResultBadge {
  key: 'trusted' | 'hearing' | 'machine' | 'ai';
  label: string;
}

/** Badges for a result, trusted first. Machine and AI translations are flagged so they are not mistaken for human work. */
export function resultBadges(h: Pick<SubtitleHit, 'trusted' | 'hearingImpaired' | 'machineTranslated' | 'aiTranslated'>): ResultBadge[] {
  const out: ResultBadge[] = [];
  if (h.trusted) out.push({ key: 'trusted', label: 'Trusted uploader' });
  if (h.hearingImpaired) out.push({ key: 'hearing', label: 'Hearing impaired' });
  if (h.machineTranslated) out.push({ key: 'machine', label: 'Machine translated' });
  if (h.aiTranslated) out.push({ key: 'ai', label: 'AI translated' });
  return out;
}

/** The release name, or a placeholder when the uploader gave none. */
export function resultTitle(h: Pick<SubtitleHit, 'release'>): string {
  return h.release.trim() || 'Unnamed release';
}

/** Where it came from, then `1 download`, `12,400 downloads` (left out when the provider gives no count), then the frame rate when the uploader gave one. */
export function resultMeta(h: Pick<SubtitleHit, 'downloads' | 'fps' | 'provider'>): string {
  const n = h.downloads.toLocaleString('en-US');
  const count = h.provider && !h.downloads ? null : `${n} download${h.downloads === 1 ? '' : 's'}`;
  const fps = h.fps ? `${Number(h.fps.toFixed(3))} fps` : null;
  return [h.provider, count, fps].filter(Boolean).join(' · ');
}

/** OpenSubtitles tracks the server adds to a session: index from 2000, title `OS <release>`. */
export function isOpenSubtitlesTrack(t: Pick<PlaySubtitle, 'index' | 'title'>): boolean {
  return t.index >= 2000 && (t.title ?? '').startsWith('OS ');
}

/** The track a download added: an OpenSubtitles track that was not in the session before (the newest, if several). */
export function pickDownloadedTrack(before: readonly number[], after: readonly PlaySubtitle[]): PlaySubtitle | undefined {
  const known = new Set(before);
  const added = after.filter((t) => isOpenSubtitlesTrack(t) && !known.has(t.index));
  return added[added.length - 1];
}

/** Text for a failed search or download. A 503 is the day's download quota running out. */
export function subtitleErrorMessage(e: unknown): string {
  if (e instanceof ApiError && e.status === 503) return e.message || 'The daily subtitle download limit is used up. Try again tomorrow.';
  if (e instanceof ApiError && e.status === 404) return 'Subtitle search is not set up on this server.';
  if (e instanceof Error) return e.message;
  return 'Something went wrong.';
}
