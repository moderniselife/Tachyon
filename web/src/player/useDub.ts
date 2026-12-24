import { useCallback, useEffect, useMemo, useRef, useState, type MutableRefObject, type RefObject } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ApiError } from '../api/client';
import { getDubStatus, startDub, useDubLanguages, useSetDub, type DubMix, type DubStatus } from '../api/dub';
import type { Preferences } from '../api/ai';
import type { PlaySession } from '../api/types';
import type { MenuItem } from '../components/Menu';
import { dubLine, dubStartError, renditionIndex, sameLanguage, sessionDubLanguage, type RenditionLike } from '../lib/dub';

/** The bits of hls.js the dub picker uses. */
export interface HlsAudio {
  audioTracks: { name?: string; url?: string | string[]; lang?: string }[];
  audioTrack: number;
}

interface NativeAudioTrack {
  label?: string;
  language?: string;
  enabled: boolean;
}

/** Switch the sound without loading the stream again: hls.js `audioTrack`, or Safari's own audio track list. */
function selectSound(hls: HlsAudio | null, video: HTMLVideoElement | null, want: 'original' | DubMix, lang: string | null): boolean {
  if (hls && hls.audioTracks?.length > 0) {
    const list: RenditionLike[] = hls.audioTracks.map((t) => ({ name: t.name, url: Array.isArray(t.url) ? t.url[0] : t.url, lang: t.lang }));
    const i = renditionIndex(list, want, lang);
    if (i < 0) return false;
    if (hls.audioTrack !== i) hls.audioTrack = i;
    return true;
  }
  const native = (video as unknown as { audioTracks?: ArrayLike<NativeAudioTrack> } | null)?.audioTracks;
  if (native && native.length > 0) {
    const arr = Array.from(native);
    const i = renditionIndex(arr.map((t) => ({ name: t.label, lang: t.language })), want, lang);
    if (i < 0) return false;
    arr.forEach((t, k) => { t.enabled = k === i; });
    return true;
  }
  return false;
}

interface Active {
  lang: string;
  mix: DubMix;
}

interface Args {
  session: PlaySession | null;
  videoRef: RefObject<HTMLVideoElement>;
  hlsRef: MutableRefObject<unknown>;
  /** The server has dubbing on (/ai/status) and this player can switch audio itself. */
  on: boolean;
  prefs: Preferences | undefined;
  /** Start the stream again from here (the new one is made with the saved dub language). */
  restart: () => void;
}

/** The "Dub into..." choices of the audio menu and the line that says how the dub is doing. */
export function useDub({ session, videoRef, hlsRef, on, prefs, restart }: Args) {
  const langs = useDubLanguages(on);
  const setDub = useSetDub();
  const qc = useQueryClient();
  const [active, setActive] = useState<Active | null>(null);
  const [error, setError] = useState<string | null>(null);
  const wasReady = useRef(false);
  const sid = session?.id ?? null;
  const tracks = session?.tracks;
  const offered = useMemo(() => sessionDubLanguage(tracks ?? []), [tracks]);
  const activeRef = useRef<Active | null>(null);
  activeRef.current = active;

  const statusKey = useMemo(() => ['ai', 'dub', 'status', sid] as const, [sid]);
  const status = useQuery({
    queryKey: statusKey,
    queryFn: ({ signal }) => getDubStatus(sid!, signal),
    enabled: on && !!sid && !!active,
    refetchInterval: (q) => (q.state.data?.state === 'preparing' ? 2500 : q.state.data?.state === 'ready' ? 15_000 : false),
    retry: false,
  });
  useEffect(() => {
    if (status.data?.state === 'ready') wasReady.current = true;
  }, [status.data?.state]);

  // Try to switch the sound now, and keep trying for a few seconds while the player is still reading the playlist.
  const timer = useRef<number>();
  const apply = useCallback((want: 'original' | DubMix, lang: string | null) => {
    window.clearInterval(timer.current);
    let tries = 0;
    const done = () => selectSound(hlsRef.current as HlsAudio | null, videoRef.current, want, lang) || ++tries > 30;
    if (done()) return;
    timer.current = window.setInterval(() => { if (done()) window.clearInterval(timer.current); }, 500);
  }, [hlsRef, videoRef]);
  useEffect(() => () => window.clearInterval(timer.current), []);

  const begin = useCallback(async (lang: string, mix: DubMix): Promise<boolean> => {
    if (!sid) return false;
    setError(null);
    try {
      const st = await startDub(sid, lang, mix, Math.round((videoRef.current?.currentTime ?? 0) * 1000));
      if (st.reloadPlaylist) return false;
      qc.setQueryData<DubStatus>(statusKey, st);
      wasReady.current = st.state === 'ready';
      setActive({ lang, mix });
      apply(mix, lang);
      return true;
    } catch (e) {
      setError(dubStartError(e instanceof ApiError ? e.status : undefined));
      return true;
    }
  }, [sid, videoRef, qc, statusKey, apply]);

  // A new stream: forget the old dub; if the profile has a default language and the stream offers it, turn it on.
  const autoFor = useRef<string | null>(null);
  useEffect(() => {
    setActive(null);
    setError(null);
    wasReady.current = false;
    if (!on || !sid || autoFor.current === sid) return;
    autoFor.current = sid;
    if (offered && sameLanguage(offered, prefs?.dubLanguage)) void begin(offered, prefs?.dubMix ?? 'duck');
  }, [sid]); // eslint-disable-line react-hooks/exhaustive-deps

  const mixNow: DubMix = active?.mix ?? prefs?.dubMix ?? 'duck';

  const pickLanguage = useCallback(async (code: string) => {
    setError(null);
    const save = setDub.mutateAsync({ dubLanguage: code, dubMix: mixNow });
    if (!sameLanguage(offered, code)) {
      // This stream was made without that dub: save the choice and open a new stream with it.
      try { await save; restart(); } catch { setError("Couldn't save that. Try again."); }
      return;
    }
    void save.catch(() => undefined);
    const inPlace = await begin(code, mixNow);
    if (!inPlace) { try { await save; restart(); } catch { setError("Couldn't save that. Try again."); } }
  }, [setDub, mixNow, offered, begin, restart]);

  const original = useCallback(() => {
    setActive(null);
    apply('original', null);
  }, [apply]);

  const pickMix = useCallback((mix: DubMix) => {
    void setDub.mutateAsync({ dubMix: mix }).catch(() => undefined);
    const a = activeRef.current;
    if (a) void begin(a.lang, mix);
  }, [setDub, begin]);

  const items: MenuItem[] = useMemo(() => {
    if (!on || !langs.data?.enabled || langs.data.languages.length === 0) return [];
    const out: MenuItem[] = [
      { key: 'dub-h', label: 'Dub into…', section: true },
      { key: 'dub-off', label: 'Original sound', selected: !active, onSelect: original },
      ...langs.data.languages.map((l) => ({
        key: `dub-${l.code}`, label: l.name, hint: 'AI dub', selected: !!active && sameLanguage(active.lang, l.code), onSelect: () => { void pickLanguage(l.code); },
      })),
      { key: 'dub-mix-h', label: 'Dub style', section: true },
      ...langs.data.mixes.map((m) => ({
        key: `dub-mix-${m.id}`, label: m.name, selected: mixNow === m.id, stay: true, onSelect: () => pickMix(m.id),
      })),
    ];
    return out;
  }, [on, langs.data, active, mixNow, original, pickLanguage, pickMix]);

  const line = error ?? (active ? dubLine(status.data, wasReady.current) : null);
  return { items, line, isError: !!error, active: !!active };
}
