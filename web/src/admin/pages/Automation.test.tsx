import { describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ToastProvider } from '../toast';
import { ConfirmProvider } from '../ui';
import Automation from './Automation';

const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });

describe('Automation page', () => {
  it('lists tokens by name and last four characters, never the token itself', async () => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        new Response(JSON.stringify({ tokens: [{ id: '1', name: 'Home Assistant', hint: 'wxyz', createdAt: new Date().toISOString(), lastUsedAt: null }] }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        }),
      ),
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
                <Automation />
              </ConfirmProvider>
            </ToastProvider>
          </MemoryRouter>
        </QueryClientProvider>,
      );
    });
    await tick();
    await tick();
    const text = host.textContent ?? '';
    expect(text).toContain('Home Assistant');
    expect(text).toContain('Ends in wxyz');
    expect(text).toContain('never used');
    expect(text).not.toContain('tat_');
    expect(host.querySelector('button[type=submit]')?.hasAttribute('disabled')).toBe(true);
    act(() => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  });
});
