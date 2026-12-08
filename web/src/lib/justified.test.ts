import { describe, expect, it } from 'vitest';
import { groupByMonth, justify, monthKey, monthLabel, ratioOf } from './justified';

const sq = { width: 100, height: 100 };
const wide = { width: 300, height: 100 };
const tall = { width: 100, height: 200 };
const rowWidth = (r: { width: number }[], gap: number) => r.reduce((s, p) => s + p.width, 0) + gap * (r.length - 1);

describe('justify', () => {
  it('fills every full row to exactly the container width', () => {
    const boxes = Array.from({ length: 30 }, (_, i) => [sq, wide, tall][i % 3]);
    const rows = justify(boxes, 900, { target: 200, gap: 4 });
    expect(rows.length).toBeGreaterThan(1);
    for (const r of rows.slice(0, -1)) expect(rowWidth(r, 4)).toBeCloseTo(900, 6);
  });
  it('keeps aspect ratios and one height per row', () => {
    const rows = justify([sq, wide, tall, sq, wide], 700, { target: 180, gap: 6 });
    for (const r of rows) for (const p of r) expect(p.height).toBeCloseTo(r[0].height, 9);
    const first = rows[0][0];
    expect(first.width / first.height).toBeCloseTo(1, 6);
  });
  it('does not stretch a short last row', () => {
    const rows = justify([sq, sq, sq, sq, sq, sq, sq], 1000, { target: 200, gap: 0 });
    const last = rows[rows.length - 1];
    expect(last[0].height).toBe(200);
    expect(rowWidth(last, 0)).toBeLessThan(1000);
  });
  it('places each photo exactly once, in order', () => {
    const boxes = Array.from({ length: 17 }, () => wide);
    expect(justify(boxes, 800, { target: 150, gap: 4 }).flat().map((p) => p.index)).toEqual(boxes.map((_, i) => i));
  });
  it('a single wide photo does not blow past the target on a narrow container', () => {
    const rows = justify([wide], 320, { target: 200, gap: 4 });
    expect(rows).toHaveLength(1);
    expect(rows[0][0].height).toBeLessThanOrEqual(200);
  });
  it('handles empty input and zero width', () => {
    expect(justify([], 800, { target: 200, gap: 4 })).toEqual([]);
    expect(justify([sq], 0, { target: 200, gap: 4 })).toEqual([]);
  });
  it('clamps panoramas and treats unknown sizes as 3:2', () => {
    expect(ratioOf({ width: 10000, height: 100 })).toBe(3);
    expect(ratioOf({ width: 10, height: 1000 })).toBe(0.4);
    expect(ratioOf({ width: null, height: null })).toBe(1.5);
  });
});

describe('month grouping', () => {
  it('keys and labels months', () => {
    expect(monthKey('2024-05-17T12:00:00Z')).toBe('2024-05');
    expect(monthLabel('2024-05')).toBe('May 2024');
  });
  it('groups consecutive photos', () => {
    const g = groupByMonth([{ takenAt: '2024-05-20T12:00:00Z' }, { takenAt: '2024-05-02T12:00:00Z' }, { takenAt: '2024-03-15T12:00:00Z' }]);
    expect(g.map((x) => [x.key, x.items.length])).toEqual([['2024-05', 2], ['2024-03', 1]]);
  });
});
