import { describe, expect, it } from 'vitest';
import { withRequestRows, type DiscoverRow, type RequestRow } from './taste';

const lib = (id: string): DiscoverRow => ({ id, title: id, style: 'poster', items: [] });
const req = (id: string, after: number): RequestRow => ({ id, title: id, subtitle: '', after, items: [] });

describe('withRequestRows', () => {
  it('places each request row after the library rows it names', () => {
    const order = withRequestRows({ rows: [lib('a'), lib('b'), lib('c')], requestRows: [req('r1', 2), req('r0', 0)] }).map((r) => r.row.id);
    expect(order).toEqual(['r0', 'a', 'b', 'r1', 'c']);
  });

  it('puts rows placed past the end at the end, and works without any', () => {
    expect(withRequestRows({ rows: [lib('a')], requestRows: [req('r', 5)] }).map((r) => r.row.id)).toEqual(['a', 'r']);
    expect(withRequestRows({ rows: [lib('a')] }).map((r) => r.kind)).toEqual(['library']);
  });
});
