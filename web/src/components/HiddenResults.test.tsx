import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { TitleCard } from '../api/types';
import { HiddenResults } from './HiddenResults';

vi.mock('../api/client', () => ({ ApiError: class extends Error {}, mediaUrl: (u: string | null) => u, api: { get: vi.fn(), post: vi.fn(), del: vi.fn() } }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const art = { poster: null, backdrop: null, thumb: null, bg: '#000', ink: '#fff' };
const wicked = { id: 'm1', kind: 'movie', title: 'Wicked: For Good', meta: '', art, playable: true } as TitleCard;

let root: Root | null = null;
let host: HTMLElement | null = null;
function mount(node: React.ReactNode) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(<QueryClientProvider client={new QueryClient()}><MemoryRouter>{node}</MemoryRouter></QueryClientProvider>));
  return host;
}
afterEach(() => { act(() => root?.unmount()); host?.remove(); root = null; host = null; });

describe('hidden by you section', () => {
  it('is folded until opened, and says how many', () => {
    const el = mount(<HiddenResults items={[wicked]} resetKey="wicked" />);
    const button = el.querySelector('button')!;
    expect(button.textContent).toContain('Hidden by you (1)');
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(el.textContent).not.toContain('Wicked: For Good');
    act(() => button.click());
    expect(button.getAttribute('aria-expanded')).toBe('true');
    expect(el.textContent).toContain('Wicked: For Good');
  });
  it('is not there when nothing was hidden', () => {
    const el = mount(<HiddenResults items={[]} resetKey="x" />);
    expect(el.innerHTML).toBe('');
  });
});
