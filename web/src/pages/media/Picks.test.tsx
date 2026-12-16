import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';

vi.mock('../../api/client', () => {
  class ApiError extends Error {}
  return { ApiError, mediaUrl: (u: string | null) => u, api: { get: vi.fn(async () => ({})), post: vi.fn(async () => ({ id: '9', status: 'approved' })), del: vi.fn() } };
});

import { WantedCard } from './Picks';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

describe('Things to request on Discover', () => {
  it('shows what was already asked for, and a plain Request for the rest', async () => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    const qc = new QueryClient();
    await act(async () => {
      root!.render(
        <QueryClientProvider client={qc}>
          <WantedCard item={{ kind: 'book', id: 'OL1W', title: 'Atomic Habits', requested: 'searching' }} media="ebook" />
          <WantedCard item={{ kind: 'book', id: 'OL2W', title: 'Dune' }} media="ebook" />
        </QueryClientProvider>,
      );
    });
    expect(host.textContent).toContain('Looking for it');
    const buttons = [...host.querySelectorAll('button')];
    expect(buttons.map((b) => b.textContent)).toEqual(['Request']);
    expect(buttons[0].getAttribute('aria-label')).toBe('Request the e-book: Dune');
  });
});
