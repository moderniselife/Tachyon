import type { Pill } from '../lib/searchMix';

const LABEL: Record<Pill, string> = { play: 'Play', request: 'Request', requested: 'Requested' };

/** Small glass chip at the bottom-left of a search result: Play (in the library), Request, or Requested. */
export function PosterPill({ pill }: { pill: Pill }) {
  return (
    <span className={`poster-pill is-${pill}`} aria-hidden="true">
      {pill === 'play' && <svg viewBox="0 0 10 10" width="0.7em" height="0.7em" aria-hidden="true"><path d="M2 1l7 4-7 4z" fill="currentColor" /></svg>}
      {pill === 'request' && <span className="poster-pill-sign">+</span>}
      {pill === 'requested' && <svg viewBox="0 0 10 10" width="0.7em" height="0.7em" aria-hidden="true"><path d="M1.5 5.2l2.4 2.3 4.6-5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" /></svg>}
      {LABEL[pill]}
    </span>
  );
}
