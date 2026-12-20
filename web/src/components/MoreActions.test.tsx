import { afterEach, describe, expect, it } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MoreActions } from './MoreActions';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  delete document.documentElement.dataset.mode;
});

function mount() {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  // Like the title page sheet: a frosted-glass ancestor, which would trap a fixed panel.
  host.style.backdropFilter = 'blur(10px)';
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(<MoreActions><button type="button">Trailer</button></MoreActions>));
}

describe('MoreActions', () => {
  it.each(['mobile', 'desktop'])('opens its panel on <body> in %s mode, outside any glass ancestor', (mode) => {
    document.documentElement.dataset.mode = mode;
    mount();
    const btn = host!.querySelector<HTMLButtonElement>('button[aria-label="More actions"]')!;
    act(() => btn.click());
    const panel = document.body.querySelector('.more-panel');
    expect(panel).not.toBeNull();
    expect(host!.contains(panel)).toBe(false);
    expect(panel!.textContent).toContain('Trailer');
    expect(btn.getAttribute('aria-expanded')).toBe('true');
  });

  it('closes on a tap outside but not on a tap inside the panel', () => {
    mount();
    act(() => host!.querySelector<HTMLButtonElement>('button[aria-label="More actions"]')!.click());
    const panel = document.body.querySelector('.more-panel')!;
    act(() => { panel.querySelector('button')!.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
    expect(document.body.querySelector('.more-panel')).not.toBeNull();
    act(() => { document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
    expect(document.body.querySelector('.more-panel')).toBeNull();
  });
});
