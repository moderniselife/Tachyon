import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, Route, Routes, useNavigate } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { findBySignature, forgetPages, signatureOf, useRestoreOnBack } from './restoreOnBack';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLElement | null = null;
function mount(node: React.ReactNode) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(node));
  return host;
}
afterEach(() => { act(() => root?.unmount()); host?.remove(); root = null; host = null; });

function Page({ name }: { name: string }) {
  const go = useNavigate();
  return (
    <div>
      <h1>{name}</h1>
      {['a', 'b'].map((row) => (
        <section key={row}>
          <a href="/title/1" onClick={(e) => { e.preventDefault(); go('/title/1'); }}>Row {row} Film One</a>
          <a href="/title/2" onClick={(e) => { e.preventDefault(); go('/title/2'); }}>Row {row} Film Two</a>
        </section>
      ))}
      <button onClick={() => go(-1)}>back</button>
    </div>
  );
}

function Shell() {
  useRestoreOnBack(true);
  return (
    <Routes>
      <Route path="/" element={<Page name="home" />} />
      <Route path="/title/:id" element={<Page name="title" />} />
    </Routes>
  );
}

describe('signatures', () => {
  it('tell the same link in two places apart', () => {
    const el = mount(<div><a href="/t/1">One</a><a href="/t/1">One</a><button aria-label="Go">x</button></div>);
    const links = Array.from(el.querySelectorAll('a'));
    const sig = signatureOf(links[1])!;
    expect(sig.nth).toBe(1);
    expect(findBySignature(sig)).toBe(links[1]);
    const go = el.querySelector('button')!;
    expect(findBySignature(signatureOf(go)!)).toBe(go);
  });
  it('are null for the page itself', () => {
    expect(signatureOf(document.body)).toBeNull();
  });
});

describe('useRestoreOnBack', () => {
  let scrollTo: ReturnType<typeof vi.fn>;
  beforeEach(() => {
    forgetPages();
    scrollTo = vi.fn();
    window.scrollTo = scrollTo as unknown as typeof window.scrollTo;
    Element.prototype.scrollIntoView = vi.fn();
    Object.defineProperty(document.documentElement, 'scrollHeight', { value: 5000, configurable: true });
    Object.defineProperty(window, 'scrollY', { value: 0, writable: true, configurable: true });
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(0), 0) as unknown as number);
  });
  afterEach(() => vi.unstubAllGlobals());

  it('goes back to the same card and scroll position, and starts a new page at the top', async () => {
    const el = mount(<MemoryRouter initialEntries={['/']}><Shell /></MemoryRouter>);
    const text = (t: string) => Array.from(el.querySelectorAll('a,button,h1')).filter((n) => n.textContent === t);
    const second = text('Row b Film Two')[0] as HTMLElement;
    act(() => { second.focus(); });
    act(() => { (window as { scrollY: number }).scrollY = 1200; window.dispatchEvent(new Event('scroll')); });
    scrollTo.mockClear();

    act(() => { second.click(); });
    expect(text('title')).toHaveLength(1);
    expect(scrollTo).toHaveBeenLastCalledWith(0, 0); // forward: the top

    scrollTo.mockClear();
    await act(async () => { (text('back')[0] as HTMLElement).click(); await new Promise((r) => setTimeout(r, 30)); });
    expect(text('home')).toHaveLength(1);
    expect(scrollTo).toHaveBeenCalledWith(0, 1200);
    expect(document.activeElement?.textContent).toBe('Row b Film Two');
  });
});
