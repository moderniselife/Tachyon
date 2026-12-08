// A small spatial focus manager for D-pad / arrow-key navigation (TV mode).

export type Dir = 'left' | 'right' | 'up' | 'down';

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

const cx = (b: Box) => (b.left + b.right) / 2;
const cy = (b: Box) => (b.top + b.bottom) / 2;

/** Gap between two 1-D intervals (0 when they overlap). */
function gap(a0: number, a1: number, b0: number, b1: number): number {
  if (b0 >= a1) return b0 - a1;
  if (a0 >= b1) return a0 - b1;
  return 0;
}

/** Fraction of the smaller interval covered by the overlap, 0..1. */
function overlap(a0: number, a1: number, b0: number, b1: number): number {
  const o = Math.min(a1, b1) - Math.max(a0, b0);
  const m = Math.min(a1 - a0, b1 - b0);
  return o > 0 && m > 0 ? Math.min(1, o / m) : 0;
}

/**
 * Pick the index of the best candidate in `dir` from `from`, or -1.
 * Candidates must lie in the half-plane of the direction (by centre, and not behind the
 * leading edge). Score = distance along the axis + a heavy penalty for cross-axis drift,
 * with a bonus for candidates that overlap the source on the cross axis (same row/column).
 */
export function pickNext(from: Box, dir: Dir, candidates: Box[]): number {
  const horizontal = dir === 'left' || dir === 'right';
  let best = -1;
  let bestScore = Infinity;
  candidates.forEach((c, i) => {
    let ahead: boolean;
    switch (dir) {
      case 'right':
        ahead = cx(c) > cx(from) && c.right > from.right - 1;
        break;
      case 'left':
        ahead = cx(c) < cx(from) && c.left < from.left + 1;
        break;
      case 'down':
        ahead = cy(c) > cy(from) && c.bottom > from.bottom - 1;
        break;
      default:
        ahead = cy(c) < cy(from) && c.top < from.top + 1;
    }
    if (!ahead) return;
    const primary = horizontal
      ? gap(from.left, from.right, c.left, c.right)
      : gap(from.top, from.bottom, c.top, c.bottom);
    const cross = horizontal
      ? gap(from.top, from.bottom, c.top, c.bottom)
      : gap(from.left, from.right, c.left, c.right);
    const ov = horizontal
      ? overlap(from.top, from.bottom, c.top, c.bottom)
      : overlap(from.left, from.right, c.left, c.right);
    const centreDrift = horizontal ? Math.abs(cy(c) - cy(from)) : Math.abs(cx(c) - cx(from));
    const centreAlong = horizontal ? Math.abs(cx(c) - cx(from)) : Math.abs(cy(c) - cy(from));
    const score = primary * 1 + centreAlong * 0.05 + cross * 4 + centreDrift * 0.5 - ov * 200;
    if (score < bestScore) {
      bestScore = score;
      best = i;
    }
  });
  return best;
}

export const KEY_DIR: Record<string, Dir> = {
  ArrowLeft: 'left',
  ArrowRight: 'right',
  ArrowUp: 'up',
  ArrowDown: 'down',
};

/** Remote "back" keys: Escape, Backspace, XF86Back, Tizen 10009, webOS 461, Android TV 4. */
export function isBackKey(e: Pick<KeyboardEvent, 'key' | 'keyCode'>): boolean {
  return e.key === 'Escape' || e.key === 'Backspace' || e.key === 'BrowserBack' || e.key === 'GoBack' || e.keyCode === 10009 || e.keyCode === 461 || e.keyCode === 4;
}

export const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), [role="slider"], [tabindex]:not([tabindex="-1"])';

function toBox(r: DOMRect): Box {
  return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
}

function visible(el: HTMLElement): boolean {
  const r = el.getBoundingClientRect();
  if (r.width === 0 || r.height === 0) return false;
  if (el.closest('[inert], [aria-hidden="true"]')) return false;
  const s = getComputedStyle(el);
  return s.visibility !== 'hidden' && s.display !== 'none';
}

export function isTextInput(el: Element | null): boolean {
  if (!el) return false;
  if (el instanceof HTMLTextAreaElement) return true;
  if (el instanceof HTMLInputElement) return !['button', 'checkbox', 'radio', 'range', 'submit'].includes(el.type);
  return (el as HTMLElement).isContentEditable;
}

/** Move DOM focus one step in `dir`. Returns the newly focused element, or null. */
export function moveFocus(dir: Dir, root: ParentNode = document): HTMLElement | null {
  const active = document.activeElement as HTMLElement | null;
  const scope = (active?.closest('[data-focus-trap]') as HTMLElement | null) ?? root;
  const all = Array.from(scope.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(visible);
  if (all.length === 0) return null;
  if (!active || active === document.body || !all.includes(active)) {
    const first = all[0];
    first.focus();
    return first;
  }
  const others = all.filter((e) => e !== active);
  const idx = pickNext(toBox(active.getBoundingClientRect()), dir, others.map((e) => toBox(e.getBoundingClientRect())));
  if (idx < 0) return null;
  const next = others[idx];
  next.focus({ preventScroll: true });
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  next.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: reduce ? 'auto' : 'smooth' });
  return next;
}
