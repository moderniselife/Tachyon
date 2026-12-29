import { afterEach, describe, expect, it } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { NavSearch } from './Shell';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLElement | null = null;
afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
});

function Where() {
  const l = useLocation();
  return <p data-testid="where">{l.pathname}{l.search}</p>;
}

function mount(path: string) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(
    <MemoryRouter initialEntries={[path]}>
      <NavSearch />
      <Routes><Route path="*" element={<Where />} /></Routes>
    </MemoryRouter>,
  ));
}

// React tracks the input's value itself, so a plain `.value =` is not seen as a change.
function type(input: HTMLInputElement, value: string) {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
  act(() => {
    set.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

describe('header search', () => {
  it('opens the Search page with what you type', () => {
    mount('/shows');
    const input = host!.querySelector<HTMLInputElement>('#nav-search')!;
    type(input, 'ted');
    expect(host!.querySelector('[data-testid=where]')!.textContent).toBe('/search?q=ted');
  });

  it('keeps the kind and categories already picked on the Search page', () => {
    mount('/search?kind=music&cat=action');
    const input = host!.querySelector<HTMLInputElement>('#nav-search')!;
    type(input, 'abba');
    expect(host!.querySelector('[data-testid=where]')!.textContent).toBe('/search?kind=music&cat=action&q=abba');
  });

  it('shows the search already in the address', () => {
    mount('/search?q=ted');
    expect(host!.querySelector<HTMLInputElement>('#nav-search')!.value).toBe('ted');
  });
});
