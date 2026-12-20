import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { pillsOf, toggled } from '../api/categories';
import { api } from '../api/client';
import { CategoryPills, parseCats } from './CategoryPills';
import { groupRows, HideCategories } from './HideCategories';

const groups = [
  { id: 'genres', name: 'Genres', items: [{ id: 'action', name: 'Action', count: 9 }, { id: 'zombies', name: 'Zombies', count: 2 }] },
  { id: 'moods', name: 'Moods', items: [{ id: 'dark', name: 'Dark', count: 4 }] },
  { id: 'length', name: 'How long you have', items: [{ id: 'under-90', name: 'Under 90', count: 3 }] },
];

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.restoreAllMocks();
});

async function mount(ui: React.ReactNode) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  await act(async () => {
    root!.render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
  });
  await act(async () => {
    await new Promise((r) => setTimeout(r, 20));
  });
  return host;
}

describe('category pills', () => {
  it('reads and edits the list in the address', () => {
    expect(parseCats('action, british,,')).toEqual(['action', 'british']);
    expect(parseCats(null)).toEqual([]);
    expect(toggled(['a'], 'b')).toEqual(['a', 'b']);
    expect(toggled(['a', 'b'], 'a')).toEqual(['b']);
  });

  it('only genres, moods and countries become pills', () => {
    expect(pillsOf(groups).map((c) => c.id)).toEqual(['action', 'zombies', 'dark']);
  });

  it('several can be picked at once, the picked come first, and Clear empties them', async () => {
    vi.spyOn(api, 'get').mockResolvedValue({ groups });
    const onChange = vi.fn();
    const el = await mount(<CategoryPills kind="movies" selected={['dark']} onChange={onChange} />);
    const names = [...el.querySelectorAll('button')].map((b) => b.textContent);
    expect(names).toEqual(['Clear', 'Dark', 'Action', 'Zombies']);
    expect(el.querySelector('button[aria-pressed="true"]')?.textContent).toBe('Dark');
    await act(async () => {
      [...el.querySelectorAll('button')].find((b) => b.textContent === 'Zombies')!.click();
    });
    expect(onChange).toHaveBeenCalledWith(['dark', 'zombies']);
    await act(async () => {
      [...el.querySelectorAll('button')].find((b) => b.textContent === 'Clear')!.click();
    });
    expect(onChange).toHaveBeenLastCalledWith([]);
  });
});

describe('hide categories', () => {
  const rows = [
    { id: 'action', name: 'Action', group: 'Genres', hidden: false },
    { id: 'anime', name: 'Anime', group: 'Genres', hidden: true },
    { id: 'dark', name: 'Dark', group: 'Moods', hidden: false },
  ];

  it('groups the rows in the order sent', () => {
    expect(groupRows(rows).map((g) => [g.name, g.rows.length])).toEqual([['Genres', 2], ['Moods', 1]]);
  });

  it('saves the whole list when one is toggled', async () => {
    vi.spyOn(api, 'get').mockResolvedValue({ categories: rows });
    const put = vi.spyOn(api, 'put').mockResolvedValue({ categories: rows });
    const el = await mount(<HideCategories profileName="Sam" />);
    expect(el.textContent).toContain('Sam');
    await vi.waitFor(() => expect(el.querySelector('button[aria-pressed="true"]')).not.toBeNull());
    expect(el.querySelector('button[aria-pressed="true"]')?.textContent).toBe('Anime');
    await act(async () => {
      [...el.querySelectorAll('button')].find((b) => b.textContent === 'Dark')!.click();
    });
    expect(put).toHaveBeenCalledWith('/categories/hidden', { ids: ['anime', 'dark'] });
    await act(async () => {
      [...el.querySelectorAll('button')].find((b) => b.textContent === 'Show everything again')!.click();
    });
    expect(put).toHaveBeenLastCalledWith('/categories/hidden', { ids: [] });
  });
});
