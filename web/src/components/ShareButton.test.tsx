import { afterEach, describe, expect, it } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { ShareButton } from './ShareButton';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

describe('ShareButton', () => {
  it('is labelled with the title and takes a class so a page can place it', () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    act(() => root!.render(<ShareButton kind="title" id="t1" name="Some Show" className="tp-share-float" />));
    const b = host.querySelector('button')!;
    expect(b.getAttribute('aria-label')).toBe('Share Some Show');
    expect(b.className).toContain('tp-share-float');
    expect(b.className).toContain('btn-icon');
  });
});
