import { describe, expect, it } from 'vitest';
import { floorToStep, gridWidth, layoutRow, nowOffset, progressAt, scrollForTime, timeTicks, timeToX, visibleCells, visibleRows, xToTime, MIN_CELL_W } from './guide';

const T0 = Date.parse('2026-12-09T10:00:00Z');
const at = (min: number) => new Date(T0 + min * 60_000).toISOString();
const prog = (a: number, b: number, id = `${a}-${b}`) => ({ id, start: at(a), stop: at(b) });

describe('guide layout math', () => {
  it('converts between time and x', () => {
    expect(timeToX(T0 + 90 * 60_000, T0, 6)).toBe(540);
    expect(xToTime(540, T0, 6)).toBe(T0 + 90 * 60_000);
    expect(gridWidth(T0, T0 + 24 * 3600_000, 6)).toBe(24 * 60 * 6);
    expect(floorToStep(T0 + 47 * 60_000)).toBe(T0 + 30 * 60_000);
  });

  it('lays out a row and clips to the window', () => {
    const cells = layoutRow([prog(-30, 30), prog(30, 90), prog(90, 150), prog(200, 260)], T0, T0 + 120 * 60_000, 6);
    expect(cells.map((c) => c.p.id)).toEqual(['-30-30', '30-90', '90-150']);
    expect(cells[0]).toMatchObject({ left: 0, width: 180, clippedStart: true, clippedEnd: false });
    expect(cells[1]).toMatchObject({ left: 180, width: 360 });
    expect(cells[2]).toMatchObject({ left: 540, width: 180, clippedEnd: true });
  });

  it('drops programmes outside the window or with no length, and keeps tiny ones visible', () => {
    const cells = layoutRow([prog(-60, 0), prog(10, 10), prog(10, 11, 'short'), prog(120, 150)], T0, T0 + 120 * 60_000, 0.1);
    expect(cells.map((c) => c.p.id)).toEqual(['short']);
    expect(cells[0].width).toBe(MIN_CELL_W);
  });

  it('picks the cells in the viewport with binary search', () => {
    const progs = Array.from({ length: 1000 }, (_, i) => prog(i * 30, i * 30 + 30, String(i)));
    const cells = layoutRow(progs, T0, T0 + 1000 * 30 * 60_000, 6);
    const vis = visibleCells(cells, 180 * 500, 1200, 0);
    expect(vis[0].p.id).toBe('499'); // its right edge touches the viewport
    expect(vis.length).toBeLessThan(10);
    expect(visibleCells(cells, 0, 400, 0).map((c) => c.p.id)).toEqual(['0', '1', '2']);
    expect(visibleCells([], 0, 100)).toEqual([]);
  });

  it('virtualises rows', () => {
    expect(visibleRows(0, 640, 1000, 64, 0)).toEqual([0, 10]);
    expect(visibleRows(6400, 640, 1000, 64, 2)).toEqual([98, 112]);
    expect(visibleRows(0, 640, 4, 64, 3)).toEqual([0, 4]);
    expect(visibleRows(999999, 640, 10, 64, 3)).toEqual([10, 10]);
  });

  it('places now and ticks', () => {
    expect(nowOffset(T0 + 30 * 60_000, T0, T0 + 3600_000, 6)).toBe(180);
    expect(nowOffset(T0 - 1, T0, T0 + 3600_000)).toBeNull();
    const ticks = timeTicks(T0, T0 + 2 * 3600_000, 30, 6);
    expect(ticks).toHaveLength(4);
    expect(ticks.map((t) => t.x)).toEqual([0, 180, 360, 540]);
  });

  it('progress and scroll targets', () => {
    expect(progressAt(prog(0, 60), T0 + 15 * 60_000)).toBe(0.25);
    expect(progressAt(prog(0, 60), T0 - 1)).toBe(0);
    expect(progressAt(prog(0, 60), T0 + 99 * 60_000)).toBe(1);
    expect(scrollForTime(T0 + 120 * 60_000, T0, 100, 6)).toBe(620);
    expect(scrollForTime(T0, T0, 100, 6)).toBe(0);
  });
});
