import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { mediaUrl } from '../api/client';
import { translateSubtitle } from '../api/ai';
import type { PlaySession, PlaySubtitle } from '../api/types';
import { nextPollMs, parseTrackHeaders, type TrackProgress } from './ai';

export interface GeneratedTracks {
  /** The session's subtitles plus the translations started in this player. */
  subtitles: PlaySubtitle[];
  /** Progress of generated tracks that are being made (by subtitle index). */
  progress: Record<number, TrackProgress>;
  /** Changes when a generated track grew: part of the `<track>` key so the browser reloads it. */
  version: (index: number) => number;
  /** Start translating subtitle `from` into `language`; resolves with the new track's index. */
  translate: (from: number, language: string) => Promise<number>;
  error: string | null;
}

/**
 * AI subtitle tracks of a play session. A generated track is made the first time it is loaded
 * and grows while it is made: while one is selected (or being translated), the server is asked
 * for its progress every few seconds and the `<track>` is reloaded when it grew.
 */
export function useGeneratedTracks(session: PlaySession | null, selected: number | null): GeneratedTracks {
  const [extra, setExtra] = useState<PlaySubtitle[]>([]);
  const [wanted, setWanted] = useState<number[]>([]);
  const [progress, setProgress] = useState<Record<number, TrackProgress>>({});
  const [versions, setVersions] = useState<Record<number, number>>({});
  const [error, setError] = useState<string | null>(null);
  const sessionId = session?.id;

  useEffect(() => {
    setExtra([]);
    setWanted([]);
    setProgress({});
    setVersions({});
    setError(null);
  }, [sessionId]);

  const subtitles = useMemo(() => [...(session?.subtitles ?? []), ...extra.filter((e) => !session?.subtitles.some((s) => s.index === e.index))], [session, extra]);
  const subRef = useRef(subtitles);
  subRef.current = subtitles;

  // Generated tracks worth watching: the selected one and those the viewer asked for.
  const watch = useMemo(
    () => subtitles.filter((t) => t.generated && (t.index === selected || wanted.includes(t.index)) && !(t.state === 'ready' && !wanted.includes(t.index))).map((t) => t.index),
    [subtitles, selected, wanted],
  );
  const watchKey = watch.join(',');

  useEffect(() => {
    if (!sessionId || watch.length === 0) return;
    let cancelled = false;
    let timer: number | undefined;
    const done = new Set<number>();
    let attempt = 0;
    const tick = async () => {
      let waiting = false;
      for (const idx of watch) {
        if (done.has(idx)) continue;
        const t = subRef.current.find((s) => s.index === idx);
        const url = t ? mediaUrl(t.url) : null;
        if (!url) continue;
        try {
          const res = await fetch(url, { cache: 'no-store' });
          if (cancelled) return;
          if (!res.ok) throw new Error(`${res.status}`);
          const p = parseTrackHeaders((n) => res.headers.get(n));
          setProgress((cur) => {
            const before = cur[idx];
            if (before && before.state === p.state && before.progress === p.progress) return cur;
            return { ...cur, [idx]: p };
          });
          setVersions((cur) => ({ ...cur, [idx]: (cur[idx] ?? 0) + 1 }));
          if (nextPollMs(p, attempt) === null) done.add(idx);
          else waiting = true;
        } catch {
          setProgress((cur) => ({ ...cur, [idx]: { state: 'failed', progress: 0, error: 'could not load the track' } }));
          done.add(idx);
        }
      }
      attempt += 1;
      if (!cancelled && waiting) timer = window.setTimeout(() => void tick(), nextPollMs(undefined, attempt) ?? 3000);
    };
    void tick();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [sessionId, watchKey]); // eslint-disable-line react-hooks/exhaustive-deps

  const translate = useCallback(
    async (from: number, language: string) => {
      if (!sessionId) throw new Error('No playback session');
      setError(null);
      try {
        const t = await translateSubtitle(sessionId, from, language);
        setExtra((cur) => (cur.some((c) => c.index === t.index) ? cur : [...cur, t]));
        setWanted((cur) => (cur.includes(t.index) ? cur : [...cur, t.index]));
        return t.index;
      } catch (e) {
        const msg = e instanceof Error ? e.message : 'Could not start the translation';
        setError(msg);
        throw e;
      }
    },
    [sessionId],
  );

  const version = useCallback((index: number) => versions[index] ?? 0, [versions]);
  return { subtitles, progress, version, translate, error };
}
