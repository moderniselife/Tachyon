import { useCallback, useState } from 'react';
import { readJson, writeJson } from './storage';

const KEY = 'tachyon.watchlist';

/** The API has no watchlist endpoint yet, so the "+" button keeps a local list. */
export function useWatchlist(id: string): [boolean, () => void] {
  const [on, setOn] = useState(() => readJson<string[]>(KEY, []).includes(id));
  const toggle = useCallback(() => {
    const list = readJson<string[]>(KEY, []);
    const next = list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
    writeJson(KEY, next);
    setOn(next.includes(id));
  }, [id]);
  return [on, toggle];
}
