import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';
import type { EpisodeCard, TitleCard } from '../api/types';
import { LandscapeCard } from './Cards';

vi.mock('../api/client', () => ({ ApiError: class extends Error {}, mediaUrl: (u: string | null) => u, api: { get: vi.fn(), post: vi.fn(), del: vi.fn() } }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const art = { poster: null, backdrop: null, thumb: null, bg: '#000', ink: '#fff' };
const episode = { id: 'e1', kind: 'episode', title: 'Pilot', meta: '', art, playable: true, progress: 0.4, showId: 's1', showTitle: 'Severance', code: 'S1E1', durationMs: 3600000, positionMs: 1200000 } as unknown as EpisodeCard;

let root: Root | null = null;
let host: HTMLElement | null = null;
function mount(node: React.ReactNode) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(<MemoryRouter>{node}</MemoryRouter>));
  return host;
}
afterEach(() => { act(() => root?.unmount()); host?.remove(); root = null; host = null; });

describe('continue watching card', () => {
  it('resumes on the card and opens the show from the (i)', () => {
    const el = mount(<LandscapeCard item={episode} />);
    expect(el.querySelector('a.card-land')!.getAttribute('href')).toBe('/play/e1');
    const info = el.querySelector('a.card-info')!;
    expect(info.getAttribute('aria-label')).toBe('More about Severance');
    expect(info.getAttribute('href')).toBe('/title/s1');
    expect(info.closest('a.card-land')).toBeNull();
  });
  it('has no extra (i) when the card already opens the page', () => {
    const el = mount(<LandscapeCard item={{ id: 'm1', kind: 'movie', title: 'Heat', meta: '', art, playable: false } as TitleCard} />);
    expect(el.querySelector('.card-info')).toBeNull();
    expect(el.querySelector('a.card-land')!.getAttribute('href')).toBe('/title/m1');
  });
});
