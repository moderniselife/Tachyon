import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { Link, MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import { usePlayDock } from './dockContext';
import { PlayerHost } from './PlayerHost';

vi.mock('../lib/auth', () => ({ useAuth: () => ({ token: 'x' }) }));
vi.mock('../lib/musicPlayer', () => ({ useMusicPlayer: () => ({ current: null }) }));
vi.mock('../pages/Player', () => ({
  PlayerInner: ({ id }: { id: string }) => {
    const d = usePlayDock();
    const nav = useNavigate();
    return (
      <div className="player" data-id={id} data-mini={String(d.mini)}>
        <video />
        <output data-testid="queue">{d.target.search}</output>
        <button type="button" onClick={() => { d.minimize(); nav('/title/2'); }}>minimise</button>
        <button type="button" onClick={d.expand}>expand</button>
        <button type="button" onClick={d.close}>close</button>
      </div>
    );
  },
}));

function Where() {
  return <output data-testid="where">{useLocation().pathname}</output>;
}

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

function mount() {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => {
    root!.render(
      <MemoryRouter initialEntries={['/title/1', '/play/7?queue=q']} initialIndex={1}>
        <Routes>
          <Route path="/play/:id" element={<Link to="/title/2">leave</Link>} />
          <Route path="*" element={<Link to="/title/2">other page</Link>} />
        </Routes>
        <PlayerHost />
        <Where />
      </MemoryRouter>,
    );
  });
  return host;
}
const press = (h: HTMLElement, label: string) => act(() => [...h.querySelectorAll('button')].find((b) => b.textContent === label)!.click());


describe('PlayerHost', () => {
  it('shows the player full size on the play page', () => {
    const h = mount();
    expect(h.querySelector('.player')?.getAttribute('data-id')).toBe('7');
    expect(h.querySelector('.player')?.getAttribute('data-mini')).toBe('false');
    expect(h.querySelector('.vdock.is-mini')).toBeNull();
  });

  it('keeps the very same video when shrunk, browsing and expanded again', () => {
    const h = mount();
    const video = h.querySelector('video')!;
    press(h, 'minimise');
    expect(h.querySelector('[data-testid="where"]')?.textContent).toBe('/title/2');
    expect(h.querySelector('video')).toBe(video);
    expect(h.querySelector('.vdock.is-mini')).not.toBeNull();
    expect(h.querySelector('.player')?.getAttribute('data-mini')).toBe('true');
    expect(h.querySelector('.vdock-grip')).not.toBeNull();
    press(h, 'expand');
    expect(h.querySelector('[data-testid="where"]')?.textContent).toBe('/play/7');
    expect(h.querySelector('[data-testid="queue"]')?.textContent).toBe('?queue=q');
    expect(h.querySelector('video')).toBe(video);
    expect(h.querySelector('.player')?.getAttribute('data-mini')).toBe('false');
  });

  it('removes the player when closed from the small window', () => {
    const h = mount();
    press(h, 'minimise');
    press(h, 'close');
    expect(h.querySelector('video')).toBeNull();
    expect(h.querySelector('.vdock')).toBeNull();
  });

  it('still ends the play when the viewer leaves the page without shrinking it', () => {
    const h = mount();
    // Back / a link while full size: no minimise first
    act(() => h.querySelector<HTMLAnchorElement>('a')?.click());
    expect(h.querySelector('video')).toBeNull();
  });
});
