import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { BookHit, MusicAlbum, RequestHit } from '../api/requests';

const calls: { method: string; path: string; body?: unknown }[] = [];
let canRequest = true;
vi.mock('../api/client', () => {
  class ApiError extends Error {}
  return {
    ApiError,
    mediaUrl: (u: string | null) => u,
    api: {
      get: vi.fn(async (path: string) => (path === '/requests/status' ? { enabled: true, canRequest, music: true, books: true } : {})),
      post: vi.fn(async (path: string, body?: unknown) => {
        calls.push({ method: 'POST', path, body });
        return { id: '1', status: 'pending', title: 'x' };
      }),
      del: vi.fn(),
    },
  };
});

import { RequestAlbumTile, RequestArtistTile, RequestBookTile, RequestPosterCard } from './SearchTiles';
import { PosterPill } from './PosterPill';
import { playTargetId, requestsInOneTap } from '../lib/searchActions';

const hit = (over: Partial<RequestHit> = {}): RequestHit => ({ mediaType: 'tv', tmdbId: 9, title: 'Ted: The Animated Series', year: 2024, overview: null, poster: null, status: 'none', titleId: null, ...over });

let root: Root | null = null;
let host: HTMLElement | null = null;
function Where() { return <i data-testid="where">{useLocation().pathname}</i>; }
async function mount(node: React.ReactNode) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () => root!.render(<QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}><MemoryRouter initialEntries={['/search']}>{node}<Where /></MemoryRouter></QueryClientProvider>));
  await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
  return host;
}
const chip = () => host!.querySelector<HTMLButtonElement>('button.poster-pill');
const where = () => host!.querySelector('[data-testid=where]')!.textContent;
afterEach(() => { act(() => root?.unmount()); host?.remove(); root = null; host = null; calls.length = 0; canRequest = true; });

describe('search chips', () => {
  it('labels a show that is not in the library and opens its request page', async () => {
    const el = await mount(<RequestPosterCard h={hit()} />);
    const link = el.querySelector('a')!;
    expect(link.getAttribute('aria-label')).toBe('Ted: The Animated Series, 2024, not in the library, request it');
    expect(link.getAttribute('href')).toBe('/tmdb/tv/9');
    expect(chip()!.textContent).toBe('+Request');
    expect(chip()!.getAttribute('aria-label')).toBe('Request Ted: The Animated Series');
  });
  it('a show chip opens the request page (seasons are a choice) and sends nothing', async () => {
    await mount(<RequestPosterCard h={hit()} />);
    await act(async () => chip()!.click());
    expect(where()).toBe('/tmdb/tv/9');
    expect(calls).toEqual([]);
  });
  it('a film chip requests it in one tap, stays on the page and turns into Requested', async () => {
    const el = await mount(<RequestPosterCard h={hit({ mediaType: 'movie', title: 'Ted', tmdbId: 7 })} />);
    await act(async () => chip()!.click());
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    expect(calls).toEqual([{ method: 'POST', path: '/requests', body: { mediaType: 'movie', tmdbId: 7 } }]);
    expect(where()).toBe('/search');
    expect(el.querySelector('.poster-pill.is-requested')?.textContent).toBe('Requested');
    expect(chip()).toBeNull();
  });
  it('says Requested once someone has asked, with nothing to press', async () => {
    const el = await mount(<RequestPosterCard h={hit({ status: 'pending' })} />);
    expect(el.querySelector('a')!.getAttribute('aria-label')).toContain('requested');
    expect(el.querySelector('.poster-pill.is-requested')?.textContent).toBe('Requested');
    expect(chip()).toBeNull();
  });
  it('hides Request for a profile that cannot request', async () => {
    canRequest = false;
    const el = await mount(<RequestPosterCard h={hit({ mediaType: 'movie' })} />);
    expect(el.querySelector('.poster-pill')).toBeNull();
  });
  it('an album chip requests the album', async () => {
    const a: MusicAlbum = { mbid: 'mb-1', title: 'Thriller', artist: 'MJ', type: 'Album', studio: true, cover: '', inLibrary: false };
    await mount(<RequestAlbumTile a={a} />);
    await act(async () => chip()!.click());
    expect(calls).toEqual([{ method: 'POST', path: '/music/requests', body: { kind: 'album', mbid: 'mb-1' } }]);
    expect(where()).toBe('/search');
  });
  it('an artist chip opens the artist request page', async () => {
    await mount(<RequestArtistTile a={{ mbid: 'ar-1', name: 'MJ' } as never} />);
    await act(async () => chip()!.click());
    expect(where()).toBe('/music/request/artist/ar-1');
    expect(calls).toEqual([]);
  });
  it('a book chip requests the book once, by its kind', async () => {
    const b: BookHit = { work: 'W1', title: 'Dune', author: 'F', year: 1965, cover: null, inLibrary: false } as BookHit;
    const el = await mount(<RequestBookTile b={b} kind="audiobook" />);
    await act(async () => chip()!.click());
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    expect(calls).toEqual([{ method: 'POST', path: '/books/requests', body: { kind: 'audiobook', work: 'W1' } }]);
    expect(el.querySelector('.poster-pill.is-requested')).not.toBeNull();
  });
  it('a Play chip is a button with its own label', async () => {
    const onPress = vi.fn();
    await mount(<PosterPill pill="play" label="Play Ted" onPress={onPress} />);
    expect(chip()!.getAttribute('aria-label')).toBe('Play Ted');
    expect(chip()!.textContent).toBe('Play');
    await act(async () => chip()!.click());
    expect(onPress).toHaveBeenCalledOnce();
  });
  it('plays a film itself and a show its next episode', () => {
    expect(playTargetId('movie', 'm1')).toBe('m1');
    expect(playTargetId('show', 's1', { id: 'e5' })).toBe('e5');
    expect(playTargetId('show', 's1', null)).toBe('s1');
    expect(requestsInOneTap('movie')).toBe(true);
    expect(requestsInOneTap('tv')).toBe(false);
  });
});
