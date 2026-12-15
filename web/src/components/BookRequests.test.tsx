import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';

const calls: { method: string; path: string; params?: unknown; body?: unknown }[] = [];
vi.mock('../api/client', () => {
  class ApiError extends Error {}
  const get = vi.fn(async (path: string, params?: unknown) => {
    calls.push({ method: 'GET', path, params });
    if (path === '/books/catalog/search')
      return { books: [{ work: 'OL893415W', title: 'Dune', author: 'Frank Herbert', year: 1965, cover: null, inLibrary: false }] };
    if (path === '/books/requests') return { canManage: false, requests: [] };
    return {};
  });
  const post = vi.fn(async (path: string, body?: unknown) => {
    calls.push({ method: 'POST', path, body });
    return { id: '1', status: 'approved', title: 'Dune' };
  });
  return { ApiError, api: { get, post, del: vi.fn() } };
});

import { BookRequests } from './BookRequests';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  calls.length = 0;
});

const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });

describe('Book requests', () => {
  it('searches for audiobooks first, switches to e-books, and requests in that form', async () => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    await act(async () => {
      root!.render(<QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}><BookRequests q="dune" /></QueryClientProvider>);
    });
    await tick();
    expect(calls.find((c) => c.path === '/books/catalog/search')?.params).toEqual({ q: 'dune', kind: 'audiobook' });
    expect(host.textContent).toContain('Frank Herbert · 1965');
    const ebooks = [...host.querySelectorAll('button')].find((b) => b.textContent === 'E-books')!;
    await act(async () => { ebooks.click(); });
    await tick();
    const req = [...host.querySelectorAll('button')].find((b) => b.textContent === 'Request e-book')!;
    await act(async () => { req.click(); });
    await tick();
    expect(calls.find((c) => c.method === 'POST')).toEqual({ method: 'POST', path: '/books/requests', body: { kind: 'ebook', work: 'OL893415W' } });
    expect(host.textContent).toContain('Approved');
  });
});
