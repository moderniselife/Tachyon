import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes } from 'react-router-dom';

const posts: unknown[] = [];
vi.mock('../../api/client', () => {
  class ApiError extends Error {}
  const get = vi.fn(async (path: string) => {
    if (path.startsWith('/music/catalog/artists/')) {
      return {
        artist: { mbid: 'a', name: 'Daft Punk', image: null, country: 'FR' },
        requested: null,
        songs: [
          { id: 'dz:1', title: 'Get Lucky', artist: 'Daft Punk', album: 'Random Access Memories', seconds: 369, inLibrary: false, requested: null },
          { id: 'dz:2', title: 'One More Time', artist: 'Daft Punk', album: 'Discovery', seconds: 320, inLibrary: true, requested: null },
        ],
        albums: [{ mbid: 'b', title: 'Discovery', artist: 'Daft Punk', year: 2001, type: 'Album', studio: true, cover: '', inLibrary: false, requested: 'searching' }],
        otherAlbums: [],
        singles: [],
      };
    }
    return {};
  });
  const post = vi.fn(async (_p: string, body: unknown) => { posts.push(body); return { id: '7', status: 'approved', title: 'Get Lucky' }; });
  return { ApiError, mediaUrl: (u: string | null) => u, api: { get, post, del: vi.fn() } };
});

vi.mock('../../components/Cards', () => ({
  Row: ({ title, children }: { title: string; children: unknown }) => <section><h2>{title}</h2>{children as never}</section>,
}));

import { MusicArtistToRequest } from './MusicToRequest';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  posts.length = 0;
});

describe("An artist's page to request from", () => {
  it('lists their songs and albums, and requests a single song', async () => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    await act(async () => {
      root!.render(
        <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
          <MemoryRouter initialEntries={['/music/request/artist/a']}>
            <Routes><Route path="/music/request/artist/:mbid" element={<MusicArtistToRequest />} /></Routes>
          </MemoryRouter>
        </QueryClientProvider>,
      );
    });
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    expect(host.textContent).toContain('Daft Punk');
    expect(host.textContent).toContain('Random Access Memories · 6:09');
    expect(host.textContent).toContain('In your library');
    expect(host.textContent).toContain('Looking for it');
    const song = [...host.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Request: Get Lucky')!;
    await act(async () => { song.click(); });
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    expect(posts).toEqual([{ kind: 'track', mbid: 'dz:1' }]);
    expect(host.querySelector('a[href="/music/request/album/b"]')).not.toBeNull();
  });
});
