import { useCallback, useEffect, useRef, useState } from 'react';
import { IconCheck } from './Icons';

/** What the Watched button shows and says. It flips at once (the server catches up behind it),
 *  says so in a short line ("Marked as watched"), and puts itself back if the server says no. */
export function useWatchedToggle(serverWatched: boolean, send: (to: boolean) => Promise<unknown>) {
  const [override, setOverride] = useState<boolean | null>(null);
  const [note, setNote] = useState('');
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  // Once the page has been read again it says the same thing, so let it speak for itself.
  useEffect(() => setOverride(null), [serverWatched]);
  const say = useCallback((text: string) => {
    setNote(text);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setNote(''), 4000);
  }, []);
  const watched = override ?? serverWatched;
  const toggle = useCallback(() => {
    const to = !watched;
    setOverride(to);
    say(to ? 'Marked as watched' : 'Marked as unwatched');
    send(to).catch(() => {
      setOverride(!to);
      say("That didn't go through. Try again.");
    });
  }, [watched, send, say]);
  return { watched, toggle, note };
}

/** The button: a tick and "Watched" when on; `all` is for a show, which marks every episode. */
export function WatchedButton({ watched, onClick, all = false }: { watched: boolean; onClick: () => void; all?: boolean }) {
  return (
    <button type="button" className="btn focusable" onClick={onClick} aria-pressed={watched}>
      {watched && <IconCheck size={20} />}
      {watched ? (all ? 'All watched' : 'Watched') : all ? 'Mark all watched' : 'Mark watched'}
    </button>
  );
}
