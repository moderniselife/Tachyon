import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { readStore, writeStore, SURROUND_KEY } from './storage';
import { surroundChoice, type SurroundChoice } from './capabilities';

export const ACCENTS = ['#7C9CFF', '#5EEAD4', '#F0B35A', '#F472B6'] as const;
export type TvSetting = 'auto' | 'on' | 'off';
export type Mode = 'tv' | 'desktop' | 'mobile';

interface Settings {
  accent: string;
  setAccent: (a: string) => void;
  tvSetting: TvSetting;
  setTvSetting: (t: TvSetting) => void;
  mode: Mode;
  /** Show the Chromecast / AirPlay buttons (and load the Cast SDK). */
  castEnabled: boolean;
  setCastEnabled: (on: boolean) => void;
  /** Turn down titles mastered louder than the rest (from the server's loudness measurement). */
  levelVolume: boolean;
  setLevelVolume: (on: boolean) => void;
  /** Keep 5.1 surround as it is: On, Off (the server mixes it down to stereo, voices louder) or Automatic (by what the audio output can do). */
  keepSurround: SurroundChoice;
  setKeepSurround: (choice: SurroundChoice) => void;
}

const Ctx = createContext<Settings | null>(null);

function query(q: string): boolean {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia(q).matches;
}

/** ?tv=1 / ?tv=0 override the stored setting (and persist it). */
function initialTvSetting(): TvSetting {
  try {
    const p = new URLSearchParams(window.location.search).get('tv');
    if (p === '1') {
      writeStore('tachyon.tv', 'on');
      return 'on';
    }
    if (p === '0') {
      writeStore('tachyon.tv', 'off');
      return 'off';
    }
  } catch {
    /* ignore */
  }
  const s = readStore('tachyon.tv');
  return s === 'on' || s === 'off' ? s : 'auto';
}

export function computeMode(tv: TvSetting, width: number, finePointer: boolean): Mode {
  if (tv === 'on') return 'tv';
  if (tv === 'auto' && width >= 1800 && !finePointer) return 'tv';
  return width <= 700 ? 'mobile' : 'desktop';
}

export function SettingsProvider({ children }: { children: ReactNode }) {
  const [accent, setAccentState] = useState(() => {
    const a = readStore('tachyon.accent');
    return a && (ACCENTS as readonly string[]).includes(a) ? a : ACCENTS[0];
  });
  const [tvSetting, setTvState] = useState<TvSetting>(initialTvSetting);
  const [castEnabled, setCastState] = useState(() => readStore('tachyon.cast') !== 'off');
  const [levelVolume, setLevelState] = useState(() => readStore('tachyon.level') !== 'off');
  const [keepSurround, setSurroundState] = useState<SurroundChoice>(() => surroundChoice(readStore(SURROUND_KEY)));
  const [size, setSize] = useState(() => ({ w: window.innerWidth, fine: query('(pointer: fine)') }));

  useEffect(() => {
    const on = () => setSize({ w: window.innerWidth, fine: query('(pointer: fine)') });
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);

  const mode = computeMode(tvSetting, size.w, size.fine);

  useEffect(() => {
    document.documentElement.style.setProperty('--accent', accent);
  }, [accent]);

  useEffect(() => {
    const el = document.documentElement;
    el.dataset.mode = mode;
    // In TV mode the layout is authored for 1920 wide at 1rem = 10px and scales with the viewport.
    el.style.fontSize = mode === 'tv' ? 'calc(100vw / 192)' : '';
  }, [mode]);

  const setAccent = useCallback((a: string) => {
    setAccentState(a);
    writeStore('tachyon.accent', a);
  }, []);
  const setTvSetting = useCallback((t: TvSetting) => {
    setTvState(t);
    writeStore('tachyon.tv', t === 'auto' ? null : t);
  }, []);

  const setCastEnabled = useCallback((on: boolean) => {
    setCastState(on);
    writeStore('tachyon.cast', on ? null : 'off');
  }, []);

  const setLevelVolume = useCallback((on: boolean) => {
    setLevelState(on);
    writeStore('tachyon.level', on ? null : 'off');
  }, []);

  const setKeepSurround = useCallback((choice: SurroundChoice) => {
    setSurroundState(choice);
    writeStore(SURROUND_KEY, choice === 'auto' ? null : choice);
  }, []);

  const value = useMemo(
    () => ({ accent, setAccent, tvSetting, setTvSetting, mode, castEnabled, setCastEnabled, levelVolume, setLevelVolume, keepSurround, setKeepSurround }),
    [accent, setAccent, tvSetting, setTvSetting, mode, castEnabled, setCastEnabled, levelVolume, setLevelVolume, keepSurround, setKeepSurround],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useSettings(): Settings {
  const v = useContext(Ctx);
  if (!v) throw new Error('SettingsProvider missing');
  return v;
}
