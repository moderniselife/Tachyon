import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ToastProvider } from '../toast';
import { ConfirmProvider } from '../ui';
import NowPlaying from './NowPlaying';

const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });

const session = (id: string, over: Record<string, unknown> = {}) => ({
  id, user: 'maya', userId: '2', profile: 'Maya', title: `Title ${id}`, group: '', kind: 'movie', titleId: '9', state: 'playing', method: 'direct',
  positionMs: 60_000, durationMs: 3_600_000, bitrateKbps: null, client: 'Tachyon Web', ip: '10.0.0.2', startedAt: new Date().toISOString(), lastSeenSecs: 1, sourceLabel: '', ...over,
});

function setup(sessions: unknown[]) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const calls: { method: string; url: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
      const method = init?.method ?? 'GET';
      if (method !== 'GET') calls.push({ method, url: String(url), body: JSON.parse(String(init?.body ?? '{}')) });
      const body = method === 'GET' ? { sessions } : { stopped: sessions.length, streams: [] };
      return new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
    }),
  );
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter>
          <ToastProvider>
            <ConfirmProvider>
              <NowPlaying />
            </ConfirmProvider>
          </ToastProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    );
  });
  return { host, calls, done: () => { act(() => root.unmount()); host.remove(); } };
}

/** jsdom has no modal dialogs: open and close by the attribute. */
function dialogs() {
  HTMLDialogElement.prototype.showModal ??= function showModal(this: HTMLDialogElement) { this.setAttribute('open', ''); };
  HTMLDialogElement.prototype.close ??= function close(this: HTMLDialogElement) { this.removeAttribute('open'); };
}

const buttons = (host: HTMLElement, text: string) => [...host.querySelectorAll('button')].filter((b) => b.textContent === text);
const type = (el: HTMLTextAreaElement, value: string) =>
  act(() => {
    const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!;
    set.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });

describe('Now Playing: stopping streams', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('stops one stream with the message the admin wrote', async () => {
    dialogs();
    const { host, calls, done } = setup([session('a1'), session('a2')]);
    await tick();
    await tick();
    expect(buttons(host, 'Stop')).toHaveLength(2);
    act(() => buttons(host, 'Stop')[1].click());
    const box = document.querySelector('dialog textarea') as HTMLTextAreaElement;
    expect(box.value).toBe('');
    expect(document.querySelector('dialog')?.textContent).toContain('This stream was stopped by the server');
    type(box, '  Server maintenance, back in 10 minutes ');
    await act(async () => { (document.querySelector('dialog button[type=submit]') as HTMLButtonElement).click(); });
    await tick();
    expect(calls).toEqual([{ method: 'POST', url: expect.stringContaining('/admin/sessions/a2/stop'), body: { message: 'Server maintenance, back in 10 minutes' } }]);
    done();
  });

  it('stops all streams, with a blank message by default', async () => {
    dialogs();
    const { host, calls, done } = setup([session('a1'), session('a2')]);
    await tick();
    await tick();
    act(() => buttons(host, 'Stop all streams')[0].click());
    expect(document.querySelector('dialog')?.textContent).toContain('all 2 streams');
    await act(async () => { (document.querySelector('dialog button[type=submit]') as HTMLButtonElement).click(); });
    await tick();
    expect(calls).toEqual([{ method: 'POST', url: expect.stringContaining('/admin/sessions/stop-all'), body: { message: '' } }]);
    done();
  });

  it('lists live TV and YouTube streams, which can be stopped but have no title page', async () => {
    const { host, done } = setup([session('l1', { kind: 'live', title: 'BBC One', titleId: '', durationMs: null, positionMs: 0 }), session('y1', { kind: 'youtube', title: 'A video', titleId: '', durationMs: null })]);
    await tick();
    await tick();
    expect(host.textContent).toContain('BBC One');
    expect(host.textContent).toContain('Live TV');
    expect(host.querySelectorAll('a[href^="/title/"]')).toHaveLength(0);
    expect(host.querySelectorAll('[role=progressbar]')).toHaveLength(0);
    expect(buttons(host, 'Stop')).toHaveLength(2);
    done();
  });

  it('offers no "Stop all streams" when nobody is watching', async () => {
    const { host, done } = setup([]);
    await tick();
    await tick();
    expect(host.textContent).toContain('Nobody is watching');
    expect(buttons(host, 'Stop all streams')).toHaveLength(0);
    done();
  });
});
