import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ToastProvider } from './toast';
import { ConfirmProvider } from './ui';
import { CoursesReview, suggestionLines, type CourseSuggestion } from './CoursesReview';
import { handleCoursesReview } from '../mock/coursesReview';

const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });

function fakeServer() {
  const calls: string[] = [];
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), 'http://x');
    const method = init?.method ?? 'GET';
    const path = url.pathname.replace(/^\/api\/v1/, '');
    if (method !== 'GET') calls.push(`${method} ${path}`);
    const r = handleCoursesReview(method, path, url.searchParams);
    if (!r) return new Response('{}', { status: 404 });
    return new Response(r.body === undefined ? null : JSON.stringify(r.body), { status: r.status, headers: { 'Content-Type': 'application/json' } });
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
        <MemoryRouter><ToastProvider><ConfirmProvider><CoursesReview /></ConfirmProvider></ToastProvider></MemoryRouter>
      </QueryClientProvider>,
    );
  });
  await tick();
  await tick();
  return { host, done: () => { act(() => root.unmount()); host.remove(); } };
}

afterEach(() => vi.unstubAllGlobals());

describe('Courses tab of Review', () => {
  it('lists waiting suggestions with reasons, and what was applied', async () => {
    fakeServer();
    const { host, done } = await mount();
    const text = host.textContent ?? '';
    expect(text).toContain('Waiting for you');
    expect(text).toContain('Complete Python Bootcamp');
    expect(text).toContain('Jose Portilla');
    expect(text).toContain('78% fairly sure');
    expect(text).toContain('The folder name carries a site tag');
    expect(text).toContain('Split into 2 sections');
    expect(text).toContain('Applied recently');
    expect(text).toContain('Logo Design Masterclass');
    expect(host.querySelector('button[aria-label^="Undo"]')).not.toBeNull();
    expect(host.querySelectorAll('button[aria-label^="Accept"]').length).toBe(4);
    done();
  });

  it('accepts, rejects and undoes through the server, and scans on request', async () => {
    const calls = fakeServer();
    const { host, done } = await mount();
    const click = async (sel: string) => { act(() => host.querySelector<HTMLButtonElement>(sel)!.click()); await tick(); await tick(); };
    await click('button[aria-label^="Accept"]');
    await click('button[aria-label^="Reject"]');
    await click('button[aria-label="Undo the change to Logo Design Masterclass"]');
    const scan = [...host.querySelectorAll('button')].find((b) => b.textContent === 'Scan now')!;
    act(() => scan.click());
    await tick();
    expect(calls).toEqual(['POST /admin/courses/review/1/accept', 'POST /admin/courses/review/2/reject', 'POST /admin/courses/review/5/undo', 'POST /admin/courses/review/scan']);
    done();
  });

  it('describes each kind of suggestion in plain words', () => {
    const s = (kind: CourseSuggestion['kind'], proposal: unknown): CourseSuggestion => ({ id: 1, kind, status: 'pending', auto: false, courseId: null, course: { title: 'T', instructor: null, category: null, description: null, lessons: null }, source: 's', folder: 'f', confidence: 0.7, explanation: '', model: null, proposal, createdAt: '', decidedAt: null });
    expect(suggestionLines(s('merge', { root: 'a/b', courses: [{ id: '1', title: 'A' }, { id: '2', title: 'B' }] }))[0]).toBe('Make 2 folders one course in a/b');
    expect(suggestionLines(s('stray', { from: { id: '1', title: 'A' }, into: { id: '2', title: 'B' }, lessons: ['x'] }))[0]).toBe('Move 1 lesson from A into B');
    expect(suggestionLines(s('details', {}))).toEqual(['No change to the details.']);
  });
});
