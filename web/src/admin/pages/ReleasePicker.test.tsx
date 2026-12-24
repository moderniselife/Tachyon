import { describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ToastProvider } from '../toast';
import ReleasePicker, { sizeLabel } from './ReleasePicker';

const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 30)); });

describe('sizeLabel', () => {
  it('reads sizes in plain units', () => {
    expect(sizeLabel(1_500_000_000)).toBe('1.5 GB');
    expect(sizeLabel(480_000_000)).toBe('480 MB');
    expect(sizeLabel(0)).toBe('—');
  });
});

describe('ReleasePicker', () => {
  it('lists what the indexer found, says why one was skipped, and sends the one picked', async () => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    const calls: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string, init?: RequestInit) => {
        calls.push(`${init?.method ?? 'GET'} ${url} ${typeof init?.body === 'string' ? init.body : ''}`);
        const body = String(url).includes('/releases')
          ? { query: 'close enough S01E02', fallback: true, releases: [
              { title: 'Close.Enough.S01E02.SECRET', size: 1, seeders: 9, indexer: 'p', fits: true, why: null, private: true },
              { title: 'Close.Enough.S01E02.1080p', size: 900_000_000, seeders: 12, indexer: 'x', fits: true, why: null },
              { title: 'Close.Enough.S01E02.480p.x264-mSD', size: 150_000_000, seeders: 3, indexer: 'x', fits: false, why: 'too small' },
            ] }
          : { id: '7', status: 'sent' };
        return new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
      }),
    );
    HTMLDialogElement.prototype.showModal ??= function () { this.setAttribute('open', ''); };
    HTMLDialogElement.prototype.close ??= function () { this.removeAttribute('open'); };
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    const onClose = vi.fn();
    act(() => {
      root.render(
        <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
          <ToastProvider>
            <ReleasePicker request={{ id: '7', title: 'Close Enough', mediaType: 'tv', missedParts: ['S01E02', 'S01E04'] }} onClose={onClose} />
          </ToastProvider>
        </QueryClientProvider>,
      );
    });
    await tick();
    expect(document.body.textContent).toContain('Close.Enough.S01E02.480p.x264-mSD');
    expect(document.body.textContent).toContain('Skipped: too small');
    expect(calls.some((c) => c.includes('/requests/7/releases') && c.includes('part=S01E02'))).toBe(true);
    const where = document.querySelector('select')!;
    expect(where.value).toBe('both');
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(where, 'debrid');
      where.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const row = [...document.querySelectorAll('tr')].find((r) => r.textContent?.includes('SECRET'))!;
    expect(row.querySelector('button')!.disabled).toBe(true); // a private one can't go to debrid
    const anyway = [...document.querySelectorAll('button')].find((b) => b.textContent === 'Send anyway');
    expect(anyway).toBeTruthy();
    await act(async () => { anyway!.click(); });
    await tick();
    expect(calls.some((c) => c.startsWith('POST') && c.includes('/requests/7/release') && c.includes('"fallback":false'))).toBe(true);
    expect(onClose).toHaveBeenCalled();
    act(() => root.unmount());
  });
});
