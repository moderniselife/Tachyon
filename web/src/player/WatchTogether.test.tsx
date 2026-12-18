import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { WatchTogether } from './WatchTogether';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLElement | null = null;
afterEach(() => { act(() => root?.unmount()); host?.remove(); root = null; host = null; });

describe('WatchTogether panel', () => {
  it('traps the D-pad inside while open and closes on Back, returning focus to its button', () => {
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    act(() => root!.render(<WatchTogether party={null} code={null} ended={null} start={vi.fn()} leave={vi.fn()} />));
    const button = host.querySelector<HTMLButtonElement>('button[aria-label="Watch together"]')!;
    act(() => button.click());
    const dialog = host.querySelector('[role="dialog"]')!;
    // moveFocus scopes arrow keys to the nearest [data-focus-trap], so nothing leaks to the controls beneath
    expect(dialog.hasAttribute('data-focus-trap')).toBe(true);
    act(() => { dialog.querySelector('button')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
    expect(host.querySelector('[role="dialog"]')).toBeNull();
    expect(document.activeElement).toBe(button);
  });
});
