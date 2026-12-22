import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { toggled } from '../api/categories';
import { api } from '../api/client';
import { CategoryPicker, parseCats, parseMatch } from './CategoryPills';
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

describe('category picker', () => {
  const tree = (path: string): unknown => {
    if (path === '/categories') return { groups };
    return { items: [] };
  };

  it('reads and edits the list in the address', () => {
    expect(parseCats('action, british,,')).toEqual(['action', 'british']);
    expect(parseCats(null)).toEqual([]);
    expect(toggled(['a'], 'b')).toEqual(['a', 'b']);
    expect(toggled(['a', 'b'], 'a')).toEqual(['b']);
  });

  it('offers Match all and Match any once two are picked', async () => {
    vi.spyOn(api, 'get').mockImplementation(async (path: string) => tree(path));
    expect(parseMatch('any')).toBe('any');
    expect(parseMatch('x')).toBe('all');
    expect(parseMatch(null)).toBe('all');
    const onMatch = vi.fn();
    const el = await mount(<CategoryPicker kind="movies" selected={['horror', 'rom-coms']} onChange={vi.fn()} match="all" onMatch={onMatch} />);
    const all = [...el.querySelectorAll('button')].find((b) => b.textContent === 'Match all')!;
    const any = [...el.querySelectorAll('button')].find((b) => b.textContent === 'Match any')!;
    expect(all.getAttribute('aria-pressed')).toBe('true');
    expect(any.getAttribute('aria-pressed')).toBe('false');
    await act(async () => any.click());
    expect(onMatch).toHaveBeenCalledWith('any');
    const one = await mount(<CategoryPicker kind="movies" selected={['horror']} onChange={vi.fn()} onMatch={onMatch} />);
    expect(one.textContent).not.toContain('Match any');
  });

  it('shows the picked categories as chips you can take off, named by the server', async () => {
    vi.spyOn(api, 'get').mockImplementation(async (path: string, params?: Record<string, unknown>) => {
      if (path === '/categories/tree' && params?.parent) {
        return { parent: { id: params.parent, name: 'Heist', path: [{ id: 'thrillers', name: 'Thrillers' }] }, items: [] };
      }
      return tree(path);
    });
    const onChange = vi.fn();
    const el = await mount(<CategoryPicker kind="movies" selected={['thrillers.kw-heist', 'dark']} onChange={onChange} />);
    const chips = [...el.querySelectorAll('button')].map((b) => b.textContent);
    expect(chips[0]).toBe('Categories (2)');
    expect(chips.slice(1, 3)).toEqual(['Thrillers › Heist', 'Thrillers › Heist']);
    await act(async () => {
      el.querySelector<HTMLButtonElement>('button[aria-label="Remove Thrillers › Heist"]')!.click();
    });
    expect(onChange).toHaveBeenCalledWith(['dark']);
  });

  it('opens Home’s sheet, drills into a category and ticks at any level', async () => {
    const get = vi.spyOn(api, 'get').mockImplementation(async (path: string, params?: Record<string, unknown>) => {
      if (path === '/categories') {
        return { groups: [{ id: 'genres', name: 'Genres', items: [{ id: 'thrillers', name: 'Thrillers', count: 12, hasChildren: true }] }] };
      }
      if (params?.parent === 'thrillers') {
        return { parent: { id: 'thrillers', name: 'Thrillers', count: 12 }, items: [{ id: 'thrillers.kw-heist', name: 'Heist', count: 7, hasChildren: false }], nextCursor: null };
      }
      return { items: [] };
    });
    const onChange = vi.fn();
    const el = await mount(<CategoryPicker kind="all" selected={[]} onChange={onChange} />);
    await act(async () => {
      [...el.querySelectorAll('button')].find((b) => b.textContent?.startsWith('Categories'))!.click();
    });
    await vi.waitFor(() => expect(document.body.textContent).toContain('Thrillers'));
    await act(async () => {
      document.querySelector<HTMLButtonElement>('button[aria-label="Sub-categories of Thrillers"]')!.click();
    });
    await vi.waitFor(() => expect(document.body.textContent).toContain('Heist'));
    expect(document.body.textContent).toContain('All of Thrillers');
    expect(get).toHaveBeenCalledWith('/categories/tree', expect.objectContaining({ parent: 'thrillers' }), expect.anything());
    await act(async () => {
      [...document.querySelectorAll('.cat-chip')].find((b) => b.textContent?.startsWith('Heist'))!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(onChange).toHaveBeenCalledWith(['thrillers.kw-heist']);
    // the sheet is a portal-less overlay: take it down with the test
    document.querySelectorAll('.cat-scrim').forEach((n) => n.remove());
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
