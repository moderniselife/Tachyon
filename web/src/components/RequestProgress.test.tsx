import { afterEach, describe, expect, it } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { RequestProgress } from './RequestProgress';
import type { RequestProgress as Progress } from '../lib/requestFlow';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
});

function show(progress: Progress | null | undefined): HTMLDivElement {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(<RequestProgress progress={progress} />));
  return host;
}

describe('RequestProgress', () => {
  it('shows a bar, the speed and the time left for a download', () => {
    const h = show({ state: 'downloading', label: 'Downloading', percent: 40, speedBps: 20_000_000, etaSecs: 120 });
    expect(h.querySelector('[role=progressbar]')?.getAttribute('aria-valuenow')).toBe('40');
    expect(h.textContent).toContain('Downloading · 40% · 20 MB/s · 2 min left');
  });

  it('shows one bar for a season pack, with the episodes in', () => {
    const h = show({ state: 'downloading', label: 'Downloading', percent: 60, episodes: { done: 3, total: 10 } });
    expect(h.querySelectorAll('[role=progressbar]')).toHaveLength(1);
    expect(h.textContent).toContain('3 of 10 episodes in');
  });

  it('says where it is queued and leaves the bar out when no percentage is known', () => {
    expect(show({ state: 'queued', label: 'Queued at Real-Debrid', percent: 0 }).textContent).toContain('Queued at Real-Debrid');
    act(() => root!.unmount());
    const h = show({ state: 'sent', label: 'Sent to the download client', percent: null });
    expect(h.querySelector('[role=progressbar]')).toBeNull();
    expect(h.textContent).toContain('Sent to the download client');
  });

  it('shows nothing for an older server, a waiting request or one in the library', () => {
    expect(show(undefined).innerHTML).toBe('');
    act(() => root!.unmount());
    expect(show({ state: 'waiting', label: 'Waiting for approval' }).innerHTML).toBe('');
    act(() => root!.unmount());
    expect(show({ state: 'available', label: 'In the library', percent: 100 }).innerHTML).toBe('');
  });
});
