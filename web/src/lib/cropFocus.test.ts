import { describe, expect, it } from 'vitest';
import { cropPosition } from './cropFocus';

const wide = 16 / 9;

describe('cropPosition', () => {
  it('puts a face near the left edge of a phone crop at the left', () => {
    // a 9:19.5 phone shows 25.9 % of a 16:9 picture; focus 0.2 wants the window at 0.0706 of 0.7413
    const p = cropPosition({ x: 0.2, y: 0.4 }, wide, 9 / 19.5);
    expect(p.x).toBeCloseTo(9.5, 0);
    expect(p.y).toBe(50);
  });
  it('centres a focus in the middle', () => {
    expect(cropPosition({ x: 0.5, y: 0.5 }, wide, 9 / 19.5).x).toBeCloseTo(50, 5);
  });
  it('stops at the picture edges', () => {
    expect(cropPosition({ x: 0.02, y: 0.5 }, wide, 9 / 19.5).x).toBe(0);
    expect(cropPosition({ x: 0.99, y: 0.5 }, wide, 9 / 19.5).x).toBe(100);
  });
  it('crops top and bottom when the box is wider than the picture', () => {
    // 2.4:1 box over 16:9: shows 74 % of the height; focus 0.3 wants the window at 0 (0.3 - 0.37 < 0)
    expect(cropPosition({ x: 0.9, y: 0.3 }, wide, 2.4)).toEqual({ x: 50, y: 0 });
    // focus 0.6: offset 0.6 - 0.37 = 0.23 of 0.26 left
    const p = cropPosition({ x: 0.9, y: 0.6 }, wide, 2.4);
    expect(p.y).toBeCloseTo(88.4, 0);
  });
  it('does nothing when nothing is cropped or sizes are unknown', () => {
    expect(cropPosition({ x: 0.1, y: 0.1 }, wide, wide)).toEqual({ x: 50, y: 50 });
    expect(cropPosition({ x: 0.1, y: 0.1 }, 0, 1)).toEqual({ x: 50, y: 50 });
  });
});
