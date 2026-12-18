import type { MouseEvent } from 'react';
import type { Pill } from '../lib/searchMix';

const LABEL: Record<Pill, string> = { play: 'Play', request: 'Request', requested: 'Requested' };

/**
 * The chip at the bottom-left of a search result: Play (in the library), Request, or Requested.
 * Given `onPress` it is a button of its own (a tap on it does not open the poster's page);
 * `label` is what a screen reader says ("Play Ted"). Without `onPress` it is only a label.
 * Colours: see --pill-* in styles/categories.css.
 */
export function PosterPill({ pill, onPress, label, busy = false }: { pill: Pill; onPress?: () => void; label?: string; busy?: boolean }) {
  const inner = (
    <>
      {pill === 'play' && <svg viewBox="0 0 10 10" width="0.7em" height="0.7em" aria-hidden="true"><path d="M2 1l7 4-7 4z" fill="currentColor" /></svg>}
      {pill === 'request' && <span className="poster-pill-sign">+</span>}
      {pill === 'requested' && <svg viewBox="0 0 10 10" width="0.7em" height="0.7em" aria-hidden="true"><path d="M1.5 5.2l2.4 2.3 4.6-5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>}
      {busy ? 'Requesting…' : LABEL[pill]}
    </>
  );
  if (!onPress || pill === 'requested') return <span className={`poster-pill is-${pill}`} aria-hidden="true">{inner}</span>;
  return (
    <button
      type="button"
      className={`poster-pill is-${pill} is-button focusable`}
      aria-label={label ?? LABEL[pill]}
      aria-busy={busy}
      disabled={busy}
      onClick={(e: MouseEvent) => {
        e.preventDefault();
        e.stopPropagation();
        onPress();
      }}
    >
      {inner}
    </button>
  );
}
