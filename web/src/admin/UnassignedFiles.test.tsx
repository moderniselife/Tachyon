import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ToastProvider } from './toast';
import { UnassignedFiles, guessWhy } from './UnassignedFiles';
import type { AdminLibrary, UnassignedGroup, UnassignedResponse } from './types';

const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });
const TB = 1024 ** 4;

const group = (over: Partial<UnassignedGroup>): UnassignedGroup => ({
  source: 'webdav', pathPrefix: 'kdrama', excludePrefixes: [], files: 100, bytes: TB, guess: 'shows',
  counts: { episodes: 100, movies: 0, music: 0, books: 0, courses: 0 },
  libraries: [{ id: '2', name: 'Shows', kind: 'shows' }], newLibraryName: 'Shows', leftOut: false, ...over,
});
const libs = [{ id: '2', name: 'Shows', kind: 'shows' }] as AdminLibrary[];

function server(groups: UnassignedGroup[], copies: UnassignedResponse['copies'] = { files: 0, bytes: 0, leftOut: { files: 0, bytes: 0 }, groups: [] }) {
  const calls: { method: string; path: string; body: unknown }[] = [];
  const open = groups.filter((g) => !g.leftOut);
  const sum = (l: UnassignedGroup[]) => ({ files: l.reduce((n, g) => n + g.files, 0), bytes: l.reduce((n, g) => n + g.bytes, 0) });
  const reply: UnassignedResponse = { groups, copies, moreGroups: 0, totals: { ...sum(groups), needRule: sum(open), leftOut: sum(groups.filter((g) => g.leftOut)), waitingForRefresh: { files: 0, bytes: 0 } } };
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), 'http://x');
    const method = init?.method ?? 'GET';
    const path = url.pathname.replace(/^\/api\/v1/, '') + url.search;
    if (method !== 'GET') calls.push({ method, path, body: init?.body ? JSON.parse(String(init.body)) : undefined });
    const body = method === 'GET' ? reply : { reassigned: 3, ok: true };
    return new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
  }));
  return calls;
}

async function mount() {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <ToastProvider><UnassignedFiles libraries={libs} /></ToastProvider>
      </QueryClientProvider>,
    );
  });
  await tick();
  await tick();
  return { host, done: () => { act(() => root.unmount()); host.remove(); } };
}

afterEach(() => vi.unstubAllGlobals());

const button = (host: HTMLElement, text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === text) as HTMLButtonElement | undefined;

describe('Files not in any library', () => {
  it('says what a folder holds in words', () => {
    expect(guessWhy(group({ counts: { episodes: 1200, movies: 3, music: 0, books: 0, courses: 0 } }))).toBe('1,200 episodes, 3 films');
  });

  it('suggests a library per folder, adds the rule on click and can leave a folder out', async () => {
    const calls = server([group({}), group({ pathPrefix: 'asiandrama/movies', guess: 'movies', libraries: [], newLibraryName: 'Movies', files: 20 })]);
    const { host, done } = await mount();
    const text = host.textContent ?? '';
    expect(text).toContain('120 files');
    expect(text).toContain('webdav/kdrama');
    expect(text).toContain('Looks like Shows');
    expect(text).toContain('Looks like Movies');
    expect(button(host, 'Create Movies library')).toBeDefined();
    await act(async () => { button(host, 'Add to Shows')!.click(); });
    await tick();
    expect(calls[0]).toMatchObject({ method: 'POST', path: '/admin/libraries/suggestions/add', body: { source: 'webdav', pathPrefix: 'kdrama', libraryId: '2' } });
    await act(async () => { button(host, 'Leave out')!.click(); });
    await tick();
    expect(calls[1]).toMatchObject({ method: 'POST', path: '/admin/libraries/left-out', body: { source: 'webdav', pathPrefix: 'kdrama' } });
    done();
  });

  it('lists what is left out and can suggest it again', async () => {
    const calls = server([group({ leftOut: true })]);
    const { host, done } = await mount();
    expect(host.textContent).toContain('Left out (1)');
    await act(async () => { button(host, 'Suggest again')!.click(); });
    await tick();
    expect(calls[0]).toMatchObject({ method: 'DELETE', path: '/admin/libraries/left-out?source=webdav&pathPrefix=kdrama' });
    done();
  });

  it('shows copies apart, with Leave out for them, not counted as missing', async () => {
    const calls = server([group({})], { files: 32458, bytes: 50 * TB, leftOut: { files: 0, bytes: 0 }, groups: [{ source: 'mounts', pathPrefix: 'webdav', files: 32458, bytes: 50 * TB, via: ['webdav971188'], leftOut: false }] });
    const { host, done } = await mount();
    const text = host.textContent ?? '';
    expect(text).toContain('32,458 copies found (55.0 TB)');
    expect(text).toContain('already in your library through another source');
    expect(text).toContain('in your library through webdav971188');
    expect(text).toContain('100 files (1.1 TB) are not in any library');
    const leave = [...host.querySelectorAll('.ad-copies button')].find((b) => b.textContent === 'Leave out') as HTMLButtonElement;
    await act(async () => { leave.click(); });
    await tick();
    expect(calls[0]).toMatchObject({ method: 'POST', path: '/admin/libraries/left-out', body: { source: 'mounts', pathPrefix: 'webdav', copiesOnly: true } });
    done();
  });
});
