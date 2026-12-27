import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { TuneLink } from '../components/TuneLink';
import Tune from './Tune';

const post = vi.fn(() => Promise.resolve(undefined));
vi.mock('../api/client', () => {
  const art = { poster: null, backdrop: null, thumb: null, bg: '#000', ink: '#fff' };
  const answers: Record<string, unknown> = {
    '/taste': { genres: { love: ['family'], avoid: [] }, titles: [] },
    '/taste/genres': [{ id: 'family', name: 'Family', art: null }],
    '/preferences': { noKids: false },
    '/taste/next': { items: [{ id: '7', kind: 'movie', title: 'Heat', year: 1995, art, runtimeMin: 170 }] },
  };
  return {
    ApiError: class extends Error {},
    mediaUrl: (u: string | null) => u,
    api: { get: vi.fn((path: string) => Promise.resolve(answers[path])), post: (...a: unknown[]) => post(...(a as [])), put: vi.fn(() => Promise.resolve({ genres: { love: [], avoid: ['family'] }, titles: [] })) },
  };
});
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLElement | null = null;
afterEach(() => { act(() => root?.unmount()); host?.remove(); });

const settle = () => act(() => new Promise((r) => setTimeout(r, 20)));
const click = async (text: string) => {
  const el = [...host!.querySelectorAll<HTMLElement>('a, button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === text);
  expect(el, text).toBeTruthy();
  act(() => el!.click());
  await settle();
};

describe('tune your recommendations', () => {
  it('opens from the heart and saves a rating', async () => {
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    const qc = new QueryClient();
    act(() => root!.render(
      <QueryClientProvider client={qc}>
        <MemoryRouter>
          <Routes>
            <Route path="/" element={<TuneLink />} />
            <Route path="/tune" element={<Tune />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    ));
    await click('Tune your recommendations');
    expect(host.textContent).toContain('Heat');
    expect(host.textContent).toContain('♥ Family');
    await click('Love it');
    expect(post).toHaveBeenCalledWith('/taste/rate', { titleId: '7', rating: 'love' });
    expect(host.textContent).toContain('That’s all for now.');
  });
});
