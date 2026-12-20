import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { useLocation } from 'react-router-dom';

/**
 * State that survives leaving a page and coming Back to it: an expanded "Show all", a search box,
 * a chosen season, a sort. It is kept per history entry (react-router's `location.key`), like the
 * scroll position in restoreOnBack.ts, so Back finds the page as it was and a fresh visit to the
 * same page (a tab, a link) starts clean. Kept in memory: a reload starts over, as it should.
 */
const saved = new Map<string, unknown>();
const MAX_SAVED = 400;

/** Test hook: forget everything. */
export function forgetPageState() {
  saved.clear();
}

export function usePageState<T>(name: string, initial: T | (() => T)): [T, (v: T | ((prev: T) => T)) => void] {
  const { key } = useLocation();
  const slot = `${key}|${name}`;
  const slotRef = useRef(slot);
  slotRef.current = slot;
  const [value, setValue] = useState<T>(() => (saved.has(slot) ? (saved.get(slot) as T) : typeof initial === 'function' ? (initial as () => T)() : initial));
  const set = useCallback((v: T | ((prev: T) => T)) => {
    setValue((prev) => {
      const next = typeof v === 'function' ? (v as (p: T) => T)(prev) : v;
      saved.delete(slotRef.current);
      saved.set(slotRef.current, next);
      if (saved.size > MAX_SAVED) saved.delete(saved.keys().next().value as string);
      return next;
    });
  }, []);
  return [value, set];
}

/**
 * A row that scrolls sideways keeps its place for Back, like usePageState. Content may arrive a
 * moment after the row, so it tries for a short while.
 */
export function usePageScrollX(name: string, el: React.RefObject<HTMLElement | null>) {
  const { key } = useLocation();
  const slot = `${key}|x:${name}`;
  useLayoutEffect(() => {
    const node = el.current;
    if (!node) return;
    const want = (saved.get(slot) as number | undefined) ?? 0;
    let raf = 0;
    let tries = 0;
    const apply = () => {
      if (want > 0) node.scrollLeft = want;
      if (want > 0 && Math.abs(node.scrollLeft - want) > 2 && tries++ < 40) raf = requestAnimationFrame(apply);
    };
    apply();
    const onScroll = () => {
      // our own restoring must not overwrite what it is restoring until it has landed
      if (tries < 40 && want > 0 && Math.abs(node.scrollLeft - want) > 2) return;
      saved.delete(slot);
      saved.set(slot, node.scrollLeft);
    };
    node.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(raf);
      node.removeEventListener('scroll', onScroll);
    };
  }, [slot, el]);
}
