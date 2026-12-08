import { useCallback, useMemo, useState } from 'react';

export type Dir = 'asc' | 'desc';
export interface SortState {
  key: string;
  dir: Dir;
}

export type SortValue = string | number | boolean | null | undefined;

/** Stable sort; nulls last in both directions; strings compare numerically and ignoring case. */
export function sortRows<T>(rows: readonly T[], sort: SortState | null, value: (row: T, key: string) => SortValue): T[] {
  if (!sort) return [...rows];
  const collator = new Intl.Collator('en', { numeric: true, sensitivity: 'base' });
  const sign = sort.dir === 'asc' ? 1 : -1;
  return rows
    .map((row, i) => ({ row, i, v: value(row, sort.key) }))
    .sort((a, b) => {
      const an = a.v == null;
      const bn = b.v == null;
      if (an || bn) return an && bn ? a.i - b.i : an ? 1 : -1;
      let c: number;
      if (typeof a.v === 'number' && typeof b.v === 'number') c = a.v - b.v;
      else if (typeof a.v === 'boolean' && typeof b.v === 'boolean') c = Number(a.v) - Number(b.v);
      else c = collator.compare(String(a.v), String(b.v));
      return c === 0 ? a.i - b.i : c * sign;
    })
    .map((x) => x.row);
}

/** Click a header: first ascending, then descending, then ascending again. */
export function nextSort(current: SortState | null, key: string, firstDir: Dir = 'asc'): SortState {
  if (current?.key === key) return { key, dir: current.dir === 'asc' ? 'desc' : 'asc' };
  return { key, dir: firstDir };
}

export function useSortable<T>(rows: readonly T[] | undefined, value: (row: T, key: string) => SortValue, initial: SortState | null = null) {
  const [sort, setSort] = useState<SortState | null>(initial);
  const toggle = useCallback((key: string, firstDir?: Dir) => setSort((s) => nextSort(s, key, firstDir)), []);
  const sorted = useMemo(() => sortRows(rows ?? [], sort, value), [rows, sort, value]);
  return { sorted, sort, toggle };
}
