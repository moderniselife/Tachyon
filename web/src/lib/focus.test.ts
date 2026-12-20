import { describe, expect, it } from 'vitest';
import { isBackKey, pickNext, verticalShift, type Box } from './focus';

const box = (left: number, top: number, w = 100, h = 60): Box => ({ left, top, right: left + w, bottom: top + h });

describe('pickNext', () => {
  // two rows of three cards
  const grid = [box(0, 0), box(120, 0), box(240, 0), box(0, 100), box(120, 100), box(240, 100)];
  it('moves along a row', () => {
    expect(pickNext(grid[0], 'right', grid.slice(1))).toBe(0);
    expect(pickNext(grid[1], 'left', [grid[0], grid[2], grid[3], grid[4], grid[5]])).toBe(0);
  });
  it('moves between rows keeping the column', () => {
    const others = grid.filter((_, i) => i !== 1);
    expect(others[pickNext(grid[1], 'down', others)]).toBe(grid[4]);
    const o2 = grid.filter((_, i) => i !== 5);
    expect(o2[pickNext(grid[5], 'up', o2)]).toBe(grid[2]);
  });
  it('returns -1 at an edge', () => {
    expect(pickNext(grid[2], 'right', grid.filter((_, i) => i !== 2))).toBe(-1);
    expect(pickNext(grid[0], 'up', grid.slice(1))).toBe(-1);
  });
  it('keeps Left and Right inside the row: no jumping to the corner above', () => {
    const lastPoster = box(1700, 600, 110, 160);
    const profileIcon = box(1800, 20, 60, 60);
    const firstPoster = box(40, 600, 110, 160);
    const logo = box(20, 20, 120, 60);
    expect(pickNext(lastPoster, 'right', [profileIcon, box(1580, 600, 110, 160)])).toBe(-1);
    expect(pickNext(firstPoster, 'left', [logo, box(170, 600, 110, 160)])).toBe(-1);
  });
  it('still moves sideways to a neighbour that only partly shares the row', () => {
    expect(pickNext(box(0, 0, 100, 100), 'right', [box(150, 70, 100, 100)])).toBe(0);
  });
  it('prefers the nearest overlapping candidate over a far diagonal one', () => {
    const from = box(0, 0, 100, 100);
    const near = box(150, 10, 100, 80);
    const diag = box(130, 400, 100, 100);
    expect(pickNext(from, 'right', [diag, near])).toBe(1);
  });
  it('handles a short row under a tall hero by picking the closest horizontally', () => {
    const hero = box(0, 0, 400, 100);
    const rowItems = [box(0, 200, 100, 100), box(150, 200, 100, 100), box(300, 200, 100, 100)];
    expect(pickNext(box(320, 0, 80, 100), 'down', [hero, ...rowItems])).toBe(3);
  });
});

describe('isBackKey', () => {
  it('recognises remote back keys', () => {
    expect(isBackKey({ key: 'Escape', keyCode: 27 })).toBe(true);
    expect(isBackKey({ key: 'Unidentified', keyCode: 10009 })).toBe(true);
    expect(isBackKey({ key: 'a', keyCode: 65 })).toBe(false);
  });
});


describe('verticalShift', () => {
  it('leaves a row that is already on screen alone', () => {
    expect(verticalShift(200, 500, 1000, 100)).toBe(0);
  });
  it('brings a row below the fold up, and one above down', () => {
    expect(verticalShift(800, 1100, 1000, 100)).toBe(200);
    expect(verticalShift(40, 300, 1000, 100)).toBe(-60);
  });
  it('lines a row taller than the screen up at its top', () => {
    expect(verticalShift(300, 1500, 1000, 100)).toBe(200);
  });
});
