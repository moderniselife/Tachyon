import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, Route, Routes, useNavigate } from 'react-router-dom';
import { forgetPageState, usePageState } from './pageState';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
let nav: ReturnType<typeof useNavigate>;

function Page() {
  const [open, setOpen] = usePageState('open', false);
  nav = useNavigate();
  return <button type="button" aria-expanded={open} onClick={() => setOpen((o) => !o)}>Show all</button>;
}

beforeEach(() => {
  forgetPageState();
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(
    <MemoryRouter initialEntries={['/list']}>
      <Routes>
        <Route path="/list" element={<Page />} />
        <Route path="/title/:id" element={<p>A title</p>} />
      </Routes>
    </MemoryRouter>,
  ));
});
afterEach(() => {
  act(() => root!.unmount());
  host!.remove();
});

const button = () => host!.querySelector('button');

describe('usePageState', () => {
  it('keeps an expanded section when you open a title and come Back', () => {
    expect(button()!.getAttribute('aria-expanded')).toBe('false');
    act(() => button()!.click());
    expect(button()!.getAttribute('aria-expanded')).toBe('true');
    act(() => nav('/title/1'));
    expect(button()).toBeNull();
    act(() => nav(-1));
    expect(button()!.getAttribute('aria-expanded')).toBe('true');
  });

  it('starts folded again on a fresh visit to the same page', () => {
    act(() => button()!.click());
    act(() => nav('/title/1'));
    act(() => nav('/list'));
    expect(button()!.getAttribute('aria-expanded')).toBe('false');
  });
});
