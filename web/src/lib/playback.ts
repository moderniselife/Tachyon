import type { PlayMethod, PlaySession, PlayTrack } from '../api/types';

export const METHOD_LABEL: Record<PlayMethod, string> = {
  direct: 'Direct play',
  remux: 'Direct stream',
  transcode: 'Transcode',
};

/** `Direct play · MKV`, `Direct stream`, `Transcode`. */
export function modeLabel(s: Pick<PlaySession, 'method' | 'container'>): string {
  const base = METHOD_LABEL[s.method ?? 'direct'];
  return s.method === 'direct' || !s.method ? `${base}${s.container !== 'other' ? ` · ${s.container.toUpperCase()}` : ''}` : base;
}

/** Image subtitles (and anything the server has no WebVTT for) can only be burned in. */
export function isBurnIn(s: Pick<PlaySession, 'subtitles'>, track: Pick<PlayTrack, 'index' | 'type'>): boolean {
  return track.type === 'subtitle' && !(s.subtitles ?? []).some((t) => t.index === track.index);
}

/** True when the server will serve this session as HLS. */
export function usesHls(s: Pick<PlaySession, 'method' | 'hlsUrl'>): boolean {
  return (s.method ?? 'direct') !== 'direct' && !!s.hlsUrl;
}

/** The audio track playing in a session: the one asked for, else the file's default. */
export function activeAudio(s: Pick<PlaySession, 'tracks'>, asked: number | null): PlayTrack | undefined {
  const audio = s.tracks.filter((t) => t.type === 'audio');
  return audio.find((t) => t.index === asked) ?? audio.find((t) => t.default) ?? audio[0];
}
