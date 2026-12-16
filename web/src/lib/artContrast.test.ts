import { describe, expect, it } from 'vitest';
import { brightness, luminance, scrimFor, SCRIM_MAX, SCRIM_MIN } from './artContrast';

describe('artContrast', () => {
  it('darkens bright art more than dark art', () => {
    expect(scrimFor(0.05)).toBe(SCRIM_MIN);
    expect(scrimFor(1)).toBeCloseTo(0.84, 3);
    expect(scrimFor(0.8)).toBeGreaterThan(scrimFor(0.3));
    expect(scrimFor(1)).toBeLessThanOrEqual(SCRIM_MAX);
  });
  it('reads luminance the WCAG way and counts a bright patch', () => {
    expect(luminance(255, 255, 255)).toBeCloseTo(1, 3);
    expect(luminance(0, 0, 0)).toBe(0);
    expect(brightness([0, 0, 0, 1])).toBe(1);
  });
});
