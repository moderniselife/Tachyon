import { useEffect } from 'react';
import type { RefObject } from 'react';
import { api } from '../api/client';

/**
 * What the profile was shown and what it did with it, for recommendations: every title card that
 * was at least half on screen, for how long, how long it held focus or the mouse, where it sat
 * (row and position), and whether it was opened. Sent in batches; the server keeps one running
 * total per profile and title (no log of scrolling), and ranking learns from it: a title shown
 * again and again but never opened sinks; a long look counts as interest.
 */
export interface Impression {
  titleId: string;
  surface: string;
  slot: number;
  visibleMs: number;
  focusMs: number;
  opened: boolean;
}

const FLUSH_MS = 20_000;
/** A card left on screen while nobody looks (a tab in the background) counts for at most this. */
const MAX_MS = 60_000;
let queue = new Map<string, Impression>();
let timer = 0;

export function recordImpression(i: Impression) {
  if (!/^\d+$/.test(i.titleId)) return;
  const key = `${i.surface}|${i.titleId}`;
  const was = queue.get(key);
  queue.set(key, was
    ? { ...was, visibleMs: Math.min(MAX_MS, was.visibleMs + i.visibleMs), focusMs: Math.min(MAX_MS, was.focusMs + i.focusMs), opened: was.opened || i.opened, slot: Math.min(was.slot, i.slot) }
    : { ...i, visibleMs: Math.min(MAX_MS, i.visibleMs), focusMs: Math.min(MAX_MS, i.focusMs) });
  if (!timer) timer = window.setTimeout(() => flushImpressions(), FLUSH_MS);
}

export function flushImpressions(leaving = false) {
  window.clearTimeout(timer);
  timer = 0;
  if (queue.size === 0) return;
  const items = [...queue.values()].map((i) => ({ ...i, visibleMs: Math.round(i.visibleMs), focusMs: Math.round(i.focusMs) }));
  queue = new Map();
  void api.post('/events/impressions', { items }, { keepalive: leaving }).catch(() => undefined);
}

if (typeof window !== 'undefined') {
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') flushImpressions(true); });
  window.addEventListener('pagehide', () => flushImpressions(true));
}

/** Watches the title cards (`[data-title]`) inside a row: visibility, focus/hover, clicks. */
export function useRowImpressions(ref: RefObject<HTMLElement | null>, surface: string) {
  useEffect(() => {
    const root = ref.current;
    if (!root || typeof IntersectionObserver === 'undefined') return;
    const visibleSince = new Map<Element, number>();
    const focusSince = new Map<Element, number>();
    const cards = () => [...root.querySelectorAll<HTMLElement>('[data-title]')];
    const slotOf = (el: Element) => Math.max(0, cards().indexOf(el as HTMLElement));
    const add = (el: Element, visibleMs: number, focusMs: number, opened = false) => {
      const id = (el as HTMLElement).dataset.title;
      if (id) recordImpression({ titleId: id, surface, slot: slotOf(el), visibleMs, focusMs, opened });
    };
    const io = new IntersectionObserver((entries) => {
      const now = performance.now();
      for (const e of entries) {
        if (e.isIntersecting && e.intersectionRatio >= 0.5) {
          if (!visibleSince.has(e.target) && document.visibilityState === 'visible') visibleSince.set(e.target, now);
        } else {
          const t = visibleSince.get(e.target);
          if (t !== undefined) { visibleSince.delete(e.target); add(e.target, now - t, 0); }
        }
      }
    }, { threshold: [0, 0.5] });
    const watched = new WeakSet<Element>();
    const observeAll = () => cards().forEach((c) => { if (!watched.has(c)) { watched.add(c); io.observe(c); } });
    observeAll();
    const mo = new MutationObserver(observeAll);
    mo.observe(root, { childList: true, subtree: true });
    const card = (t: EventTarget | null) => (t instanceof Element ? t.closest('[data-title]') : null);
    const start = (e: Event) => { const c = card(e.target); if (c && !focusSince.has(c)) focusSince.set(c, performance.now()); };
    const end = (e: Event) => {
      const c = card(e.target);
      const t = c ? focusSince.get(c) : undefined;
      if (c && t !== undefined && !c.contains((e as FocusEvent).relatedTarget as Node | null)) { focusSince.delete(c); add(c, 0, performance.now() - t); }
    };
    const click = (e: Event) => { const c = card(e.target); if (c) add(c, 0, 0, true); };
    root.addEventListener('focusin', start);
    root.addEventListener('focusout', end);
    root.addEventListener('mouseover', start);
    root.addEventListener('mouseout', end);
    root.addEventListener('click', click, true);
    return () => {
      const now = performance.now();
      visibleSince.forEach((t, el) => add(el, now - t, 0));
      focusSince.forEach((t, el) => add(el, 0, now - t));
      io.disconnect();
      mo.disconnect();
      root.removeEventListener('focusin', start);
      root.removeEventListener('focusout', end);
      root.removeEventListener('mouseover', start);
      root.removeEventListener('mouseout', end);
      root.removeEventListener('click', click, true);
    };
  }, [ref, surface]);
}
