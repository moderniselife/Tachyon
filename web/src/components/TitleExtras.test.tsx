import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter } from 'react-router-dom';

let mode: 'tv' | 'desktop' = 'tv';
vi.mock('../lib/settings', () => ({ useSettings: () => ({ mode }) }));

import { FactsBlock } from './TitleExtras';
import { FOCUSABLE } from '../lib/focus';

let root: Root | null = null;
let host: HTMLElement | null = null;
async function mount(node: React.ReactNode) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () => root!.render(<MemoryRouter>{node}</MemoryRouter>));
}
afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
});

describe('FactsBlock (the About lines)', () => {
  it('takes focus line by line on a TV, so Down can reach it and the page scrolls to it', async () => {
    mode = 'tv';
    await mount(<FactsBlock facts={{ tmdbId: 1, status: 'Released', studios: ['Alloy Entertainment'] } as never} />);
    const stops = host!.querySelectorAll<HTMLElement>('.about-list > div');
    expect(stops.length).toBeGreaterThan(0);
    stops.forEach((s) => expect(s.matches(FOCUSABLE)).toBe(true));
  });

  it('is plain text elsewhere: not a tab stop', async () => {
    mode = 'desktop';
    await mount(<FactsBlock facts={{ tmdbId: 1, status: 'Released', studios: ['Alloy Entertainment'] } as never} />);
    const rows = host!.querySelectorAll<HTMLElement>('.about-list > div');
    expect(rows.length).toBeGreaterThan(0);
    rows.forEach((s) => expect(s.matches(FOCUSABLE)).toBe(false));
  });
});
