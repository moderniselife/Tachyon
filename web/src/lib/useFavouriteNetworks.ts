import { useCallback, useState } from 'react';
import { readJson, writeJson } from './storage';

const KEY = 'tachyon.live.favouriteNetworks';

/** The networks this browser's viewer starred: they come first on Live TV and steer the billboard. */
export function useFavouriteNetworks(): [string[], (id: string) => void] {
  const [ids, setIds] = useState<string[]>(() => readJson<string[]>(KEY, []).filter((x) => typeof x === 'string'));
  const toggle = useCallback((id: string) => {
    setIds((cur) => {
      const next = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
      writeJson(KEY, next);
      return next;
    });
  }, []);
  return [ids, toggle];
}
