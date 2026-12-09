import { describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import LanguageNotice from './LanguageNotice';

describe('LanguageNotice', () => {
  it('renders on a title page outside the admin panel without crashing', () => {
    vi.stubGlobal('fetch', vi.fn(() => new Promise(() => {})));
    const qc = new QueryClient();
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    const root = createRoot(document.createElement('div'));
    const errors: unknown[] = [];
    const spy = vi.spyOn(console, 'error').mockImplementation((e) => errors.push(e));
    act(() => {
      root.render(
        <QueryClientProvider client={qc}>
          <MemoryRouter>
            <LanguageNotice id="1" kind="movie" />
          </MemoryRouter>
        </QueryClientProvider>,
      );
    });
    spy.mockRestore();
    expect(errors.map(String).join(' ')).not.toContain('ToastProvider');
    act(() => root.unmount());
    vi.unstubAllGlobals();
  });
});
