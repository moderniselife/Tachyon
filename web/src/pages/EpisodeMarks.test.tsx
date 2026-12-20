import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router-dom';
import { api } from '../api/client';
import type { EpisodeCard } from '../api/types';
import { EpisodeMarks } from './Title';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.restoreAllMocks();
});

async function mount(ep: Partial<EpisodeCard>) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  await act(async () => {
    root!.render(<QueryClientProvider client={qc}><MemoryRouter><EpisodeMarks ep={{ id: '7', code: 'S1E2', ...ep } as EpisodeCard} /></MemoryRouter></QueryClientProvider>);
  });
  return host;
}

describe('an episode row marks one episode watched', () => {
  it('ticks at once, says so, and a second tap takes it back, on the episode own routes', async () => {
    vi.spyOn(api, 'get').mockResolvedValue({ favorites: [], ratings: {} });
    const post = vi.spyOn(api, 'post').mockResolvedValue(undefined as never);
    const del = vi.spyOn(api, 'del').mockResolvedValue(undefined as never);
    const el = await mount({ watched: false });
    const btn = () => el.querySelector('button[aria-label*="atched"]') as HTMLButtonElement;
    expect(btn().getAttribute('aria-pressed')).toBe('false');
    expect(btn().getAttribute('aria-label')).toBe('Mark S1E2 watched');
    await act(async () => btn().click());
    expect(post).toHaveBeenCalledWith('/titles/7/watched');
    expect(btn().getAttribute('aria-pressed')).toBe('true');
    expect(el.querySelector('[role=status]')?.textContent).toBe('Marked as watched');
    await act(async () => btn().click());
    expect(del).toHaveBeenCalledWith('/titles/7/watched');
    expect(btn().getAttribute('aria-pressed')).toBe('false');
    expect(el.querySelector('[role=status]')?.textContent).toBe('Marked as unwatched');
  });

  it('shows an episode that is already watched as Watched', async () => {
    vi.spyOn(api, 'get').mockResolvedValue({ favorites: [], ratings: {} });
    const el = await mount({ watched: true });
    expect(el.querySelector('button[aria-pressed="true"]')?.getAttribute('aria-label')).toContain('Watched S1E2');
  });
});
