import { useEffect, useRef, useState } from 'react';
import { usePlexWatchActions, type PlexLinkStart } from '../api/plexWatch';
import { useSettings } from '../lib/settings';

/**
 * Links this profile's Plex account. On a computer or phone it opens Plex's sign-in page; on a TV
 * it shows a four-character code to type at plex.tv/link on another device.
 */
export function PlexLink({ onLinked, label = 'Link Plex', primary = false, autoFocus = false }: {
  onLinked?: (username?: string) => void;
  label?: string;
  primary?: boolean;
  autoFocus?: boolean;
}) {
  const act = usePlexWatchActions();
  const { mode } = useSettings();
  const tv = mode === 'tv';
  const [pin, setPin] = useState<PlexLinkStart | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const pollRef = useRef(act.poll.mutateAsync);
  pollRef.current = act.poll.mutateAsync;
  const linkedRef = useRef(onLinked);
  linkedRef.current = onLinked;

  useEffect(() => {
    if (!pin) return;
    let stop = false;
    let timer: ReturnType<typeof setTimeout>;
    const tick = async () => {
      try {
        const r = await pollRef.current();
        if (stop) return;
        if (r.status === 'linked') {
          setPin(null);
          linkedRef.current?.(r.username);
          return;
        }
        if (r.status === 'expired') {
          setPin(null);
          setProblem('That sign-in timed out. Try linking again.');
          return;
        }
      } catch {
        // keep asking until it expires
      }
      if (!stop) timer = setTimeout(() => void tick(), 2000);
    };
    timer = setTimeout(() => void tick(), 2000);
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [pin]);

  const start = () => {
    setProblem(null);
    // open the window now, while the click still counts, and point it at Plex once the code is back
    const win = tv ? null : window.open('', '_blank');
    act.start.mutate(tv, {
      onSuccess: (p) => {
        setPin(p);
        if (win) win.location.href = p.url;
      },
      onError: () => {
        win?.close();
        setProblem('Couldn’t reach plex.tv. Check this server is online and try again.');
      },
    });
  };

  if (pin) {
    return (
      <div className="plex-link" role="status">
        {tv ? (
          <>
            <p className="plex-link-step">On your phone or computer, go to <strong>plex.tv/link</strong> and enter</p>
            <p className="plex-link-code">{pin.code}</p>
          </>
        ) : (
          <p className="plex-link-step">
            Sign in to Plex in the tab that opened and allow Tachyon.{' '}
            <a href={pin.url} target="_blank" rel="noreferrer" className="focusable">Open it again</a>
          </p>
        )}
        <p className="plex-link-wait">Waiting for Plex…</p>
        <button type="button" className="btn focusable" onClick={() => setPin(null)}>Cancel</button>
      </div>
    );
  }
  return (
    <>
      <button type="button" className={`btn ${primary ? 'btn-primary btn-lg' : ''} focusable`} disabled={act.start.isPending} onClick={start} autoFocus={autoFocus}>
        {act.start.isPending ? 'Opening Plex…' : label}
      </button>
      {problem && <p className="plex-link-error" role="alert">{problem}</p>}
    </>
  );
}
