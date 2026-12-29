import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { installTooltips, tooltipName, TOOLTIP_DELAY_MS } from './tooltips';

const make = (html: string) => {
  const host = document.createElement('div');
  host.innerHTML = html;
  document.body.appendChild(host);
  return host.firstElementChild as HTMLElement;
};

describe('tooltipName', () => {
  it('names icon-only buttons', () => {
    expect(tooltipName(make('<button aria-label="Fullscreen"><svg></svg></button>'))).toBe('Fullscreen');
    expect(tooltipName(make('<button title="Info"><svg></svg></button>'))).toBe('Info');
  });
  it('skips buttons that already show a word, and unnamed ones', () => {
    expect(tooltipName(make('<button aria-label="Play">Play</button>'))).toBeNull();
    expect(tooltipName(make('<button><svg></svg></button>'))).toBeNull();
  });
});

describe('the popover', () => {
  let off: () => void;
  beforeEach(() => {
    vi.useFakeTimers();
    off = installTooltips();
  });
  afterEach(() => {
    off();
    vi.useRealTimers();
    document.body.innerHTML = '';
  });
  const tip = () => document.querySelector('.tooltip')?.textContent ?? null;

  it('shows the name after the delay, not before, and goes when the pointer leaves', () => {
    const b = make('<button aria-label="Chapters"><svg></svg></button>');
    b.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS - 50);
    expect(tip()).toBeNull();
    vi.advanceTimersByTime(60);
    expect(tip()).toBe('Chapters');
    b.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
    expect(tip()).toBeNull();
  });

  it('never shows if the pointer leaves first, and a click closes it', () => {
    const b = make('<button aria-label="Info"><svg></svg></button>');
    b.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
    b.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
    vi.advanceTimersByTime(1000);
    expect(tip()).toBeNull();
    b.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
    vi.advanceTimersByTime(400);
    expect(tip()).toBe('Info');
    b.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    expect(tip()).toBeNull();
  });

  it('takes over from the browser title so the name is not shown twice', () => {
    const b = make('<button title="Cast"><svg></svg></button>');
    b.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
    vi.advanceTimersByTime(400);
    expect(b.hasAttribute('title')).toBe(false);
    b.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
    expect(b.getAttribute('title')).toBe('Cast');
  });
});
