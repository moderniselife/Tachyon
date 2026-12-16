import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router-dom';

const calls: { method: string; path: string; body?: unknown }[] = [];
vi.mock('../api/client', () => {
  class ApiError extends Error {}
  const get = vi.fn(async (path: string) => {
    calls.push({ method: 'GET', path });
    if (path === '/music/catalog/search')
      return {
        artists: [{ mbid: 'a1', name: 'Radiohead', country: 'GB' }],
        albums: [
          { mbid: 'b1', title: 'OK Computer', artist: 'Radiohead', year: 1997, type: 'Album', studio: true, cover: '', inLibrary: false },
          { mbid: 'b2', title: 'Kid A', artist: 'Radiohead', year: 2000, type: 'Album', studio: true, cover: '', inLibrary: true },
        ],
      };
    if (path === '/music/requests')
      return { canManage: false, requests: [{ id: '7', kind: 'album', mbid: 'b9', title: 'In Rainbows', artist: 'Radiohead', watch: false, status: 'sent', detail: 'Sent x (FLAC)', userName: 'joe', createdAt: '2026-12-15T00:00:00Z' }] };
    return {};
  });
  const post = vi.fn(async (path: string, body?: unknown) => {
    calls.push({ method: 'POST', path, body });
    return { id: '8', status: 'approved', title: 'OK Computer' };
  });
  return { ApiError, api: { get, post, del: vi.fn() } };
});

import { MusicRequests } from './MusicRequests';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  calls.length = 0;
});

async function mount() {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  await act(async () => {
    root!.render(
      <QueryClientProvider client={qc}>
        <MemoryRouter><MusicRequests q="radiohead" /></MemoryRouter>
      </QueryClientProvider>,
    );
  });
  await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
  return host;
}

describe('Music requests', () => {
  it('lists artists and albums, marks what the library has, and requests an album', async () => {
    const h = await mount();
    expect(h.textContent).toContain('Radiohead');
    expect(h.textContent).toContain('OK Computer');
    expect(h.textContent).toContain('In your library'); // Kid A
    expect(h.textContent).toContain('Downloading'); // In Rainbows, sent
    const btn = [...h.querySelectorAll('button')].find((b) => b.textContent === 'Request album')!;
    await act(async () => { btn.click(); });
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    expect(calls.find((c) => c.method === 'POST')).toEqual({ method: 'POST', path: '/music/requests', body: { kind: 'album', mbid: 'b1' } });
    expect(h.textContent).toContain('Approved');
  });

  it('requests a whole artist, with new albums by default', async () => {
    const h = await mount();
    const btn = [...h.querySelectorAll('button')].find((b) => b.textContent === 'Request every studio album')!;
    await act(async () => { btn.click(); });
    expect(calls.find((c) => c.method === 'POST')?.body).toEqual({ kind: 'artist', mbid: 'a1', watch: true });
  });
});
