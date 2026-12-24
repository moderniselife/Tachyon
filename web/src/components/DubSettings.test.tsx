import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { api } from '../api/client';

vi.mock('../lib/auth', () => ({ useAuth: () => ({ profile: { name: 'Amy' } }) }));
import { DubSettings } from './DubSettings';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  vi.restoreAllMocks();
});

const dub = { enabled: true, languages: [{ code: 'ar-EG', name: 'Arabic (Egyptian)' }], mixes: [{ id: 'duck', name: 'Underneath' }, { id: 'voice', name: 'Voices only' }], preferred: { language: null, mix: 'duck' } };

async function mount(features: object, languages: object = dub) {
  vi.spyOn(api, 'get').mockImplementation(((path: string) => Promise.resolve(path === '/ai/status' ? { enabled: true, features, languages: [] } : languages)) as never);
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  await act(async () => { root!.render(<QueryClientProvider client={qc}><DubSettings /></QueryClientProvider>); });
  for (let i = 0; i < 3; i++) await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
}

describe('dub settings', () => {
  it('is hidden when the server has no dubbing', async () => {
    await mount({ dubbing: false });
    expect(api.get).not.toHaveBeenCalledWith('/ai/dub/languages', undefined, expect.anything());
    expect(host!.textContent).toBe('');
  });
  it('is hidden on a profile the owner keeps dubbing from', async () => {
    await mount({ dubbing: true }, { ...dub, enabled: false, languages: [], kidsBlocked: true });
    expect(api.get).toHaveBeenCalledWith('/ai/dub/languages', undefined, expect.anything());
    expect(host!.textContent).toBe('');
  });
  it('saves the default language', async () => {
    const put = vi.spyOn(api, 'put').mockResolvedValue({ subtitleLanguage: null, dubLanguage: 'ar-EG', dubMix: 'duck' } as never);
    await mount({ dubbing: true });
    const sel = host!.querySelector('#set-dublang') as HTMLSelectElement;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(sel, 'ar-EG');
      sel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(put).toHaveBeenCalledWith('/preferences', { dubLanguage: 'ar-EG' });
  });
});
