import { useEffect, useLayoutEffect, useRef } from 'react';
import { useLocation, useNavigationType } from 'react-router-dom';
import { FOCUSABLE } from './focus';

/**
 * Back puts the page the way it was: same scroll position and, on a TV, the same card focused.
 * Pages are rebuilt when you come back to them, so what the person had is written down per
 * history entry (react-router's `location.key`) while they are on it, and put back on a Back
 * (a "POP" navigation). Any other navigation starts at the top.
 */

/** Which focusable thing it was: what it says or links to, and which of the look-alikes (the same
 * title can be in two rows). */
export interface Signature {
  id: string;
  nth: number;
}

interface Entry {
  y: number;
  focus: Signature | null;
}

const entries = new Map<string, Entry>();
const MAX_ENTRIES = 60;

function idOf(el: HTMLElement): string {
  const what = el.getAttribute('href') ?? el.getAttribute('aria-label') ?? (el.textContent ?? '').trim().slice(0, 60);
  return `${el.tagName}|${what}`;
}

function focusables(root: ParentNode): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE));
}

export function signatureOf(el: Element | null, root: ParentNode = document): Signature | null {
  const target = (el as HTMLElement | null)?.closest?.(FOCUSABLE) as HTMLElement | null | undefined;
  if (!target || target === document.body) return null;
  const id = idOf(target);
  return { id, nth: focusables(root).filter((e) => idOf(e) === id).indexOf(target) };
}

export function findBySignature(sig: Signature, root: ParentNode = document): HTMLElement | null {
  const same = focusables(root).filter((e) => idOf(e) === sig.id);
  return same[sig.nth] ?? same[0] ?? null;
}

function entryFor(key: string): Entry {
  let e = entries.get(key);
  if (!e) {
    e = { y: 0, focus: null };
    entries.set(key, e);
    if (entries.size > MAX_ENTRIES) entries.delete(entries.keys().next().value as string);
  }
  return e;
}

/** Test hook: forget everything. */
export function forgetPages() {
  entries.clear();
}

/**
 * Scrolls back to `saved.y` and refocuses, retrying for a couple of seconds because the page's
 * content comes in over a few frames. Stops as soon as the person scrolls or presses something.
 */
function restore(saved: Entry, focus: boolean): () => void {
  let stopped = false;
  let tries = 0;
  let raf = 0;
  const stop = () => {
    stopped = true;
    cancelAnimationFrame(raf);
    window.removeEventListener('keydown', stop, true);
    window.removeEventListener('pointerdown', stop, true);
    window.removeEventListener('wheel', stop, true);
  };
  window.addEventListener('keydown', stop, true);
  window.addEventListener('pointerdown', stop, true);
  window.addEventListener('wheel', stop, true);
  const step = () => {
    if (stopped) return;
    tries += 1;
    const tall = document.documentElement.scrollHeight >= saved.y + window.innerHeight - 2;
    if (tall) window.scrollTo(0, saved.y);
    let focused = !focus || !saved.focus;
    if (!focused && saved.focus) {
      const el = findBySignature(saved.focus);
      if (el) {
        el.focus({ preventScroll: true });
        // a card inside a row that scrolls sideways: bring it into view there, the page stays put
        el.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' as ScrollBehavior });
        focused = true;
      }
    }
    if ((tall && focused) || tries >= 120) {
      stop();
      return;
    }
    raf = requestAnimationFrame(step);
  };
  step();
  return stop;
}

/**
 * Call once in the shell. `restoreFocus`: a TV or keyboard session, where focus is the cursor
 * (on a phone or with a mouse only the scroll position comes back).
 */
export function useRestoreOnBack(restoreFocus: boolean): void {
  const location = useLocation();
  const type = useNavigationType();
  const current = useRef(location.key);

  // What the person does on this page goes into this page's entry.
  useLayoutEffect(() => {
    current.current = location.key;
  }, [location.key]);

  useEffect(() => {
    const onScroll = () => {
      entryFor(current.current).y = window.scrollY;
    };
    const onFocus = (e: FocusEvent) => {
      if (restoreFocus) entryFor(current.current).focus = signatureOf(e.target as Element);
    };
    window.addEventListener('scroll', onScroll, { passive: true });
    document.addEventListener('focusin', onFocus);
    return () => {
      window.removeEventListener('scroll', onScroll);
      document.removeEventListener('focusin', onFocus);
    };
  }, [restoreFocus]);

  useEffect(() => {
    if (location.hash) return;
    const saved = type === 'POP' ? entries.get(location.key) : undefined;
    if (!saved) {
      window.scrollTo(0, 0);
      return;
    }
    // a copy: scrolling while the page fills in must not overwrite what we are restoring
    return restore({ y: saved.y, focus: saved.focus }, restoreFocus);
  }, [location.pathname]); // eslint-disable-line react-hooks/exhaustive-deps
}
