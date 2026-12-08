import { useMarks, useToggleWatchlist } from '../api/hooks';

/** On the watchlist of the active profile, and a toggle. */
export function useWatchlist(id: string): [boolean, () => void] {
  const { data } = useMarks();
  const toggle = useToggleWatchlist();
  const on = data?.watchlist.includes(id) ?? false;
  return [on, () => toggle.mutate({ id, on: !on })];
}
