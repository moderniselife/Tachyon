import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';
import type { RequestHit } from '../api/requests';
import { RequestPosterCard } from './SearchTiles';
import { PosterPill } from './PosterPill';

vi.mock('../api/client', () => ({ ApiError: class extends Error {}, mediaUrl: (u: string | null) => u, api: { get: vi.fn(), post: vi.fn(), del: vi.fn() } }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const hit = (over: Partial<RequestHit> = {}): RequestHit => ({ mediaType: 'tv', tmdbId: 9, title: 'Ted: The Animated Series', year: 2024, overview: null, poster: null, status: 'none', titleId: null, ...over });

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

describe('search tiles', () => {
  it('labels a title that is not in the library "Request" and opens its request page', () => {
    const el = mount(<RequestPosterCard h={hit()} />);
    const link = el.querySelector('a')!;
    expect(link.getAttribute('aria-label')).toBe('Ted: The Animated Series, 2024, not in the library, request it');
    expect(link.getAttribute('href')).toBe('/tmdb/tv/9');
    expect(el.querySelector('.poster-pill.is-request')?.textContent).toBe('+Request');
  });
  it('says Requested once someone has asked', () => {
    const el = mount(<RequestPosterCard h={hit({ status: 'pending' })} />);
    expect(el.querySelector('a')!.getAttribute('aria-label')).toContain('requested');
    expect(el.querySelector('.poster-pill.is-requested')?.textContent).toBe('Requested');
  });
  it('shows Play for the library', () => {
    const el = mount(<PosterPill pill="play" />);
    expect(el.querySelector('.poster-pill.is-play')?.textContent).toBe('Play');
  });
});
