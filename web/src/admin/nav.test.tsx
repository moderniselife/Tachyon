import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const get = vi.hoisted(() => vi.fn());
vi.mock('../api/client', async (orig) => ({ ...(await orig<typeof import('../api/client')>()), api: { get, post: vi.fn(), put: vi.fn(), del: vi.fn() } }));
vi.mock('../lib/auth', () => ({ useAuth: () => ({ user: { id: 'u1', name: 'joe', admin: true } }) }));

import AdminLayout from './AdminLayout';
import { navBadges } from './attention';
import { findInAdmin, SETTING_PAGE } from './search';
import { groupOf, NAV } from './nav';
import routes from './routes.tsx?raw';

const PAGES = NAV.flatMap((g) => g.pages);
const SETTINGS = [
  { key: 'transcode_max_sessions', label: 'Max simultaneous transcodes', group: 'playback' as const, description: 'Further requests are refused until one finishes.' },
  { key: 'server_name', label: 'Server name', group: 'general' as const, description: 'Shown on the sign-in page.' },
];

describe('admin navigation', () => {
  it('lists every page the router has, once', () => {
    const routed = [...routes.matchAll(/path="([a-z-]+)"/g)].map((m) => `/admin/${m[1]}`);
    expect(routed.length).toBeGreaterThan(25);
    expect(PAGES.map((p) => p.to).filter((t) => t !== '/admin').sort()).toEqual([...new Set(routed)].sort());
    expect(new Set(PAGES.map((p) => p.icon)).size).toBe(PAGES.length);
  });
  it('knows the group of a page and of the pages under it', () => {
    expect(groupOf('/admin')?.id).toBe('overview');
    expect(groupOf('/admin/channels/12')?.id).toBe('tv');
    expect(groupOf('/admin/plex-history')?.pages.find((p) => p.to === '/admin/plex-history')).toBeTruthy();
    expect(groupOf('/admin/nope')).toBeUndefined();
  });
  it('sends every setting to a page that exists', () => {
    for (const to of Object.values(SETTING_PAGE)) expect(PAGES.some((p) => p.to === to)).toBe(true);
  });
});

describe('Find', () => {
  it('shows every page and no settings before anything is typed', () => {
    const r = findInAdmin('  ', SETTINGS);
    expect(r.groups.flatMap((g) => g.pages)).toHaveLength(PAGES.length);
    expect(r.settings).toEqual([]);
  });
  it('finds pages by other words and settings by name, linking to the setting', () => {
    expect(findInAdmin('iptv').groups[0].pages[0].label).toBe('Live TV');
    expect(findInAdmin('max TRANSCODES', SETTINGS).settings).toEqual([{ key: 'transcode_max_sessions', label: 'Max simultaneous transcodes', where: 'Playback', to: '/admin/playback#setting-transcode_max_sessions' }]);
    expect(findInAdmin('zzz', SETTINGS)).toEqual({ groups: [], settings: [] });
  });
});

describe('counts beside pages', () => {
  it('leaves out what is zero or unknown', () => expect(navBadges({ playing: 0, review: undefined })).toEqual({}));
  it('marks Requests when nothing can be found, and keeps the count', () =>
    expect(navBadges({ requests: 2, searchBroken: true }).requests).toEqual({ count: 2, bad: true, text: '2 waiting for approval, searching is broken' }));
  it('counts what waits and dots what is broken', () => {
    expect(navBadges({ requests: 1, down: 2, healthFailed: true })).toEqual({
      requests: { count: 1, text: '1 waiting for approval' },
      sources: { count: 0, bad: true, text: '2 sources are down' },
      health: { count: 0, bad: true, text: 'the latest check failed' },
    });
  });
});

describe('AdminLayout', () => {
  let root: Root;
  let host: HTMLElement;
  beforeEach(() => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    HTMLDialogElement.prototype.showModal ??= function () { this.setAttribute('open', ''); };
    HTMLDialogElement.prototype.close ??= function () { this.removeAttribute('open'); };
    localStorage.clear();
    get.mockImplementation((path: string) => {
      if (path === '/requests') return Promise.resolve({ items: [{ id: '1', status: 'pending', backend: 'native' }, { id: '2', status: 'pending', backend: 'native' }, { id: '3', status: 'failed', backend: 'native' }] });
      if (path === '/admin/settings') return Promise.resolve({ settings: SETTINGS });
      return Promise.reject(new Error('down'));
    });
  });
  afterEach(() => hide());
  const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 30)); });
  const hide = () => { act(() => root.unmount()); host.remove(); };
  const show = async (at = '/admin') => {
    host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root.render(
        <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
          <MemoryRouter initialEntries={[at]}>
            <Routes><Route path="/admin" element={<AdminLayout />}><Route index element={<p>home</p>} /><Route path="*" element={<p>page</p>} /></Route></Routes>
          </MemoryRouter>
        </QueryClientProvider>,
      ),
    );
    await tick();
  };
  const one = <T extends HTMLElement>(sel: string) => host.querySelector<T>(sel);
  const link = (to: string) => one(`.ad-side .ad-nav-link[href="${to}"]`);
  const head = (name: string) => [...host.querySelectorAll<HTMLElement>('.ad-side .ad-nav-head')].find((b) => b.textContent?.startsWith(name))!;

  it('folds a group, keeps its count in sight and remembers', async () => {
    await show();
    expect(link('/admin/requests')?.textContent).toContain('2');
    act(() => head('Requests').click());
    expect(head('Requests').getAttribute('aria-expanded')).toBe('false');
    expect(link('/admin/charts')).toBeNull();
    expect(head('Requests').textContent).toContain('2 waiting for approval');
    hide();
    await show();
    expect(link('/admin/charts')).toBeNull();
  });
  it('opens the group of the page you land on', async () => {
    localStorage.setItem('tachyon.admin.folded', '["server"]');
    await show('/admin/logs');
    expect(link('/admin/logs')?.getAttribute('aria-current')).toBe('page');
  });
  it('opens Find with Ctrl K and goes to the first match on Enter', async () => {
    await show();
    act(() => { window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true })); });
    const box = one<HTMLInputElement>('.ad-find input')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(box, 'xmltv');
      box.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => { one('.ad-find form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
    await tick();
    expect(one('.ad-find')).toBeNull();
    expect(link('/admin/livetv')?.getAttribute('aria-current')).toBe('page');
  });
  it('has every page in the phone menu, which closes when one is chosen', async () => {
    await show();
    act(() => one('[aria-label="Menu"]')!.click());
    expect([...host.querySelectorAll('.ad-menu .ad-nav-link')].map((a) => a.getAttribute('href'))).toEqual(PAGES.map((p) => p.to));
    act(() => one('.ad-menu .ad-nav-link[href="/admin/about"]')!.click());
    expect(one('.ad-menu')).toBeNull();
  });
});
