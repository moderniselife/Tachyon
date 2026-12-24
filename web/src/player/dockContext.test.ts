import { describe, expect, it } from 'vitest';
import { clampPos } from './dockContext';

describe('clampPos', () => {
  it('leaves a window that fits where it is', () => {
    expect(clampPos({ x: 100, y: 200 }, 300, 170, 1200, 800)).toEqual({ x: 100, y: 200 });
  });
  it('pulls a window dragged off the edges back on screen', () => {
    expect(clampPos({ x: -50, y: -10 }, 300, 170, 1200, 800)).toEqual({ x: 8, y: 8 });
    expect(clampPos({ x: 5000, y: 5000 }, 300, 170, 1200, 800)).toEqual({ x: 892, y: 622 });
  });
  it('copes with a screen smaller than the window', () => {
    expect(clampPos({ x: 50, y: 50 }, 300, 170, 200, 100)).toEqual({ x: 8, y: 8 });
  });
});
