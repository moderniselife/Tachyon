import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const h = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn(), post: vi.fn(), del: vi.fn() }));
vi.mock('../../api/client', async (orig) => ({ ...(await orig<typeof import('../../api/client')>()), api: h, authFetch: vi.fn() }));

import { ConfirmProvider } from '../ui';
import { ToastProvider } from '../toast';
import { bySection, changeText, matchesSearch } from '../serverSettings';
import type { SettingItem, SettingsResponse } from '../types';
import ServerSettings from './ServerSettings';

const item = (over: Partial<SettingItem>): SettingItem => ({
  key: 'x', label: 'X', group: 'general', section: 'general', type: 'int', description: 'An explanation.', value: 1, default: 1, restart: false, min: null, max: null, options: [], ...over,
});
const SETTINGS: SettingItem[] = [
  item({ key: 'transcode_max_sessions', label: 'Simultaneous transcodes', section: 'playback', description: 'Most video transcodes running at once.', value: 2, default: 2, min: 0, max: 64 }),
  item({ key: 'parallel_per_stream', label: 'Connections per stream', section: 'sources', description: 'Most connections one stream may read ahead over.', value: 6, default: 6, min: 1, max: 64, unit: 'connections', restart: true, saved: true }),
  item({ key: 'posters_per_hour', label: 'Generated posters per hour', section: 'jobs', description: 'Titles without a poster.', value: 40, default: 40, unit: 'per hour', restart: true }),
  item({ key: 'dvr_pad_after_secs', label: 'Keep recording after the end', section: 'livetv', description: 'Extra time recorded.', value: 180, default: 180, unit: 'seconds' }),
  item({ key: 'email_signin_enabled', label: 'Allow signing in by email', section: 'email', type: 'bool', description: 'Sign in with a link.', value: false, default: false }),
  item({ key: 'ingest_key', label: 'File events key', section: 'security', type: 'secret', description: 'Shared secret for file events.', value: '', default: '', isSet: true, restart: true }),
  item({ key: 'metadata_country', label: 'Age rating country', section: 'library', type: 'string', description: 'Country for age ratings.', value: 'AU', default: 'AU' }),
  item({ key: 'config_backup_cadence', label: 'Back up tachyon.toml at most', group: 'configbackup', section: 'configbackup', type: 'select', description: 'How often.', value: 'daily', default: 'daily', options: ['change', 'hourly', 'daily', 'weekly'] }),
];
const DATA: SettingsResponse = {
  settings: SETTINGS,
  config: [{ key: 'listen', value: '0.0.0.0:8790', note: '' }],
  remote: { listen: null, publicUrl: '', enabled: false },
  restartPending: ['parallel_per_stream'],
  canRestart: true,
  configFile: { name: 'tachyon.toml', writable: true, note: null, backupFolder: 'tachyon-config-backups' },
};

describe('the pure parts', () => {
  it('groups settings and searches names, keys and explanations', () => {
    expect(bySection(SETTINGS.filter((s) => s.section !== 'configbackup'), '').map((s) => s.title)).toEqual([
      'Playback and streaming', 'Sources and read-ahead', 'Background jobs', 'Live TV', 'Email', 'Security', 'Library and metadata',
    ]);
    expect(bySection(SETTINGS, 'parallel').map((s) => s.items.map((i) => i.key))).toEqual([['parallel_per_stream']]);
    expect(bySection(SETTINGS, 'read ahead over').flatMap((s) => s.items.map((i) => i.key))).toEqual(['parallel_per_stream']);
    expect(matchesSearch(SETTINGS[0], 'TRANSCODES running')).toBe(true);
    expect(matchesSearch(SETTINGS[0], 'zebra')).toBe(false);
    expect(bySection(SETTINGS, 'zebra')).toEqual([]);
  });
  it('writes a change in words, and a secret only as changed', () => {
    expect(changeText({ secret: false, old: 8, new: 16, action: 'change' })).toBe('8 to 16');
    expect(changeText({ secret: false, old: true, new: false, action: 'change' })).toBe('On to Off');
    expect(changeText({ secret: true, old: null, new: null, action: 'change' })).toBe('changed');
    expect(changeText({ secret: false, old: 16, new: 8, action: 'reset' })).toBe('back to the default (8)');
  });
});

describe('Server settings page', () => {
  let root: Root;
  let host: HTMLElement;
  beforeEach(() => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    HTMLDialogElement.prototype.showModal ??= function () { this.setAttribute('open', ''); };
    HTMLDialogElement.prototype.close ??= function () { this.removeAttribute('open'); };
    h.get.mockImplementation((path: string) => {
      if (path === '/admin/settings') return Promise.resolve(DATA);
      if (path.startsWith('/admin/settings/history')) return Promise.resolve({ history: [{ id: 1, at: '2026-12-30T01:00:00Z', by: 'root', key: 'ingest_key', label: 'File events key', secret: true, old: null, new: null, action: 'change', canUndo: false }] });
      if (path === '/admin/settings/backups') return Promise.resolve({ backups: [{ name: 'tachyon.toml.bak-20261230T010000Z', at: '2026-12-30T01:00:00Z', bytes: 2048 }] });
      return Promise.reject(new Error('unexpected ' + path));
    });
    h.put.mockResolvedValue({ saved: ['parallel_per_stream'], restartRequired: ['parallel_per_stream'], canRestart: true, file: { written: true, backup: null, error: null } });
    h.post.mockResolvedValue({ warned: false, inSecs: 0 });
  });
  afterEach(() => { act(() => root.unmount()); host.remove(); vi.clearAllMocks(); });
  const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 30)); });
  const show = async () => {
    host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root.render(
        <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
          <ToastProvider><ConfirmProvider><MemoryRouter><ServerSettings /></MemoryRouter></ConfirmProvider></ToastProvider>
        </QueryClientProvider>,
      ),
    );
    await tick();
  };
  const type = (el: HTMLInputElement, value: string) => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
    act(() => { set.call(el, value); el.dispatchEvent(new Event('input', { bubbles: true })); });
  };
  const button = (text: string) => [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === text);

  it('shows every group with a default, a range and a restart note for each setting', async () => {
    await show();
    const titles = [...host.querySelectorAll('.ad-card-head h2, .ad-card-head h3, .ad-card h2, .ad-card h3')].map((e) => e.textContent);
    for (const t of ['Playback and streaming', 'Sources and read-ahead', 'Background jobs', 'Live TV', 'Email', 'Security', 'Library and metadata']) expect(titles).toContain(t);
    const text = host.textContent ?? '';
    expect(text).toContain('Default: 6 connections');
    expect(text).toContain('Allowed: 1 to 64 connections');
    expect(text).toContain('Applies after a restart');
    expect(text).toContain('Stays in tachyon.toml');
    expect(text).toContain('Change in tachyon.toml');
    expect(text).toContain('0.0.0.0:8790');
  });

  it('keeps a banner up while a saved change waits for a restart, and restarts on request', async () => {
    await show();
    expect(host.textContent).toContain('Restart pending.');
    expect(host.textContent).toContain('Connections per stream');
    await act(async () => { button('Restart now')!.click(); });
    expect(h.post).toHaveBeenCalledWith('/admin/settings/restart');
  });

  it('searches across all the settings', async () => {
    await show();
    const box = host.querySelector<HTMLInputElement>('input[type="search"]')!;
    type(box, 'ahead over');
    expect(host.textContent).toContain('Connections per stream');
    expect(host.textContent).not.toContain('Generated posters per hour');
    type(box, 'zebra');
    expect(host.textContent).toContain('No setting matches');
  });

  it('never shows a secret, only whether it is set, with a field to replace it', async () => {
    await show();
    const text = host.textContent ?? '';
    expect(text).toContain('File events key');
    expect(text).toMatch(/Set\s*Remove|Set/);
    const field = host.querySelector<HTMLInputElement>('input[type="password"]')!;
    expect(field.value).toBe('');
    expect(field.placeholder).toContain('replace');
    // history says changed, not to what
    expect(text).toContain('changed');
  });

  it('offers Restart now or Later right after a save that needs one', async () => {
    await show();
    const field = [...host.querySelectorAll<HTMLInputElement>('input')].find((i) => i.value === '6')!;
    type(field, '8');
    await act(async () => { host.querySelector<HTMLFormElement>('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
    await tick();
    expect(h.put).toHaveBeenCalledWith('/admin/settings', { parallel_per_stream: 8 });
    expect(host.textContent).toContain('This change requires a restart.');
    expect(button('Later')).toBeTruthy();
    act(() => button('Later')!.click());
    expect(host.textContent).not.toContain('This change requires a restart.');
  });

  it('refuses a number outside its range before sending it', async () => {
    await show();
    const field = [...host.querySelectorAll<HTMLInputElement>('input')].find((i) => i.value === '6')!;
    type(field, '500');
    await act(async () => { host.querySelector<HTMLFormElement>('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
    expect(h.put).not.toHaveBeenCalled();
    expect(host.textContent).toMatch(/between 1 and 64|at most 64/);
  });
});
