import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { SettingsProvider } from '../lib/settings';
import WhatToWatch from './WhatToWatch';

const art = { poster: null, backdrop: null, thumb: null, bg: '#000', ink: '#fff' };
const card = (id: string, title: string) => ({ id, kind: 'movie', title, year: 2020, badge: null, art, meta: '1 h 30 min', progress: null, playable: true });
const get = vi.fn((path: string, params?: Record<string, string>) => {
  if (path !== '/what-to-watch') return Promise.resolve({ watchlist: [], favorites: [], ratings: {} });
  const exclude = (params?.exclude ?? '').split(',');
  const all = ['1', '2', '3', '4', '5', '6'].filter((id) => !exclude.includes(id));
  return Promise.resolve({
    picks: all.map((id) => ({ ...card(id, `Film ${id}`), reason: `Because you loved Film 0 (${id})`, detail: '1 h 24 min', overview: null })),
    loosened: params?.time === 'quick' ? ['time'] : [],
    shelves: params?.kind ? [] : [{ id: 'gems', title: 'Hidden gems you never opened', subtitle: 'Well reviewed', items: ['7', '8', '9'].map((id) => card(id, `Gem ${id}`)) }],
    personalised: true,
  });
});
vi.mock('../api/client', () => ({
  ApiError: class extends Error {},
  mediaUrl: (u: string | null) => u,
  api: { get: (...a: unknown[]) => get(...(a as [string, Record<string, string>])) },
}));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLElement | null = null;
afterEach(() => { act(() => root?.unmount()); host?.remove(); get.mockClear(); });

const settle = () => act(() => new Promise((r) => setTimeout(r, 30)));
const click = async (text: string) => {
  const el = [...host!.querySelectorAll<HTMLElement>('a, button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === text || b.textContent?.startsWith(text));
  expect(el, text).toBeTruthy();
  act(() => el!.click());
  await settle();
};
const lastParams = () => [...get.mock.calls].reverse().find((c) => c[0] === '/what-to-watch')?.[1];

async function open() {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(
    <SettingsProvider>
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/what-to-watch']}>
          <Routes><Route path="/what-to-watch" element={<WhatToWatch />} /></Routes>
        </MemoryRouter>
      </QueryClientProvider>
    </SettingsProvider>,
  ));
  await settle();
}

describe('not sure what to watch', () => {
  it('asks the questions in turn and shows a pick with its reason', async () => {
    await open();
    expect(host!.textContent).toContain('Film or show?');
    expect(host!.textContent).toContain('Hidden gems you never opened');
    await click('Film');
    expect(host!.textContent).toContain('What’s the mood?');
    await click('Cozy');
    expect(host!.textContent).toContain('How much time have you got?');
    expect(host!.textContent).toContain('A full film');
    await click('Under 90 minutes');
    expect(host!.textContent).toContain('Who’s watching?');
    await click('The family, with kids');
    expect(lastParams()).toEqual({ kind: 'movie', mood: 'cozy', time: 'quick', audience: 'family', like: undefined, exclude: undefined });
    expect(host!.textContent).toContain('Film 1');
    expect(host!.textContent).toContain('Because you loved Film 0 (1)');
    expect(host!.textContent).toContain('1 h 24 min');
    expect(host!.textContent).toContain('Nothing fit that exactly, so I set aside the time.');
  });

  it('moves on with Something else, and narrows with More like this and Not this', async () => {
    await open();
    await click('Surprise me');
    expect(lastParams()).toEqual({ kind: undefined, mood: undefined, time: undefined, audience: undefined, like: undefined, exclude: undefined });
    expect(host!.querySelector('.wtw-pick h2')?.textContent).toBe('Film 1');
    await click('Something else');
    expect(host!.querySelector('.wtw-pick h2')?.textContent).toBe('Film 2');
    const calls = get.mock.calls.length;
    await click('More like Film 4');
    expect(lastParams()).toMatchObject({ like: '4' });
    expect(host!.querySelector('.wtw-pick h2')?.textContent).toBe('Film 1');
    await click('Not Film 2');
    expect(lastParams()).toMatchObject({ like: '4', exclude: '2' });
    expect(get.mock.calls.length).toBeGreaterThan(calls);
    expect(host!.textContent).not.toContain('Film 2');
  });

  it('can start over after the answers', async () => {
    await open();
    await click('Show');
    await click('Any mood');
    await click('No limit');
    await click('Just me');
    expect(host!.textContent).toContain('Film 1');
    await click('Start over');
    expect(host!.textContent).toContain('Film or show?');
  });
});
