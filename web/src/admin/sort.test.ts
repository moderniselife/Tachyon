import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { describe, expect, it } from 'vitest';
import { nextSort, sortRows, useSortable } from './sort';

const rows = [
  { n: 'file10', v: 3 },
  { n: 'File2', v: null as number | null },
  { n: 'file1', v: 9 },
];
const val = (r: (typeof rows)[number], k: string) => (k === 'n' ? r.n : r.v);

describe('sortRows', () => {
  it('sorts names naturally and case-insensitively', () => {
    expect(sortRows(rows, { key: 'n', dir: 'asc' }, val).map((r) => r.n)).toEqual(['file1', 'File2', 'file10']);
  });
  it('keeps nulls last in both directions', () => {
    expect(sortRows(rows, { key: 'v', dir: 'asc' }, val).map((r) => r.v)).toEqual([3, 9, null]);
    expect(sortRows(rows, { key: 'v', dir: 'desc' }, val).map((r) => r.v)).toEqual([9, 3, null]);
  });
  it('does not mutate the input and is a copy without a sort', () => {
    const copy = sortRows(rows, null, val);
    expect(copy).toEqual(rows);
    expect(copy).not.toBe(rows);
  });
  it('cycles direction on repeated clicks', () => {
    const a = nextSort(null, 'n');
    expect(a).toEqual({ key: 'n', dir: 'asc' });
    expect(nextSort(a, 'n')).toEqual({ key: 'n', dir: 'desc' });
    expect(nextSort(a, 'v', 'desc')).toEqual({ key: 'v', dir: 'desc' });
  });
});

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function renderHook<T>(hook: () => T) {
  const result = { current: undefined as unknown as T };
  const Probe = () => {
    result.current = hook();
    return null;
  };
  act(() => createRoot(document.createElement('div')).render(createElement(Probe)));
  return { result };
}

describe('useSortable', () => {
  it('re-sorts when toggled', () => {
    const { result } = renderHook(() => useSortable(rows, val));
    expect(result.current.sorted.map((r) => r.n)).toEqual(['file10', 'File2', 'file1']);
    act(() => result.current.toggle('n'));
    expect(result.current.sorted.map((r) => r.n)).toEqual(['file1', 'File2', 'file10']);
    act(() => result.current.toggle('n'));
    expect(result.current.sort).toEqual({ key: 'n', dir: 'desc' });
  });
});
