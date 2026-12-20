import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { HOLD_MS, installHoldToAdd } from './holdToAdd';

let off: () => void;
let clicks: string[];
let card: HTMLElement;
let record: (e: Event) => void;

function pointer(type: string, target: Element, init: { pointerType?: string; x?: number; y?: number } = {}) {
  const e = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: init.x ?? 0, clientY: init.y ?? 0 });
  Object.defineProperty(e, 'pointerType', { value: init.pointerType ?? 'touch' });
  target.dispatchEvent(e);
  return e;
}

beforeEach(() => {
  vi.useFakeTimers();
  document.body.innerHTML = `<div class="card card-poster"><span class="art">Poster</span><button class="mark-btn" aria-pressed="false">+</button></div>`;
  card = document.querySelector('.card-poster')!;
  clicks = [];
  record = (e) => clicks.push((e.target as Element).className);
  document.body.addEventListener('click', record);
  off = installHoldToAdd(document);
});
afterEach(() => {
  off();
  document.body.removeEventListener('click', record);
  vi.useRealTimers();
});

describe('hold to add', () => {
  it('presses the + once after a deliberate hold, and swallows the tail click', () => {
    const art = card.querySelector('.art')!;
    pointer('pointerdown', art);
    vi.advanceTimersByTime(HOLD_MS + 10);
    expect(clicks).toEqual(['mark-btn']);
    pointer('pointerup', art);
    art.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    expect(clicks).toEqual(['mark-btn']);
  });

  it('does not fire the + after the browser menu: a hold with a context menu, then a tap on the +', () => {
    const btn = card.querySelector('.mark-btn')!;
    btn.setAttribute('aria-pressed', 'true'); // already added: nothing to press
    const art = card.querySelector('.art')!;
    pointer('pointerdown', art);
    vi.advanceTimersByTime(HOLD_MS + 10);
    const menu = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    art.dispatchEvent(menu);
    expect(menu.defaultPrevented).toBe(true);
    pointer('pointercancel', art);
    btn.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    expect(clicks).toEqual([]);
  });

  it('leaves a plain tap, a scroll and a mouse right-click alone', () => {
    const art = card.querySelector('.art')!;
    pointer('pointerdown', art);
    pointer('pointerup', art);
    vi.advanceTimersByTime(HOLD_MS + 10);
    expect(clicks).toEqual([]);
    pointer('pointerdown', art, { x: 0 });
    pointer('pointermove', art, { x: 40 });
    vi.advanceTimersByTime(HOLD_MS + 10);
    expect(clicks).toEqual([]);
    vi.advanceTimersByTime(10_000);
    const tap = new MouseEvent('click', { bubbles: true, cancelable: true });
    card.querySelector('.mark-btn')!.dispatchEvent(tap);
    expect(clicks).toEqual(['mark-btn']);
    const right = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    art.dispatchEvent(right);
    expect(right.defaultPrevented).toBe(false);
  });
});
