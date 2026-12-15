import { describe, expect, it } from 'vitest';
import { healthColour, healthPosition, healthText } from './channelHealth';

describe('channel health', () => {
  it('runs from red through amber to green', () => {
    expect(healthColour(0.05)).toBe('hsl(0 72% 52%)');
    expect(healthColour(0.5)).toBe('hsl(60 72% 52%)');
    expect(healthColour(0.95)).toBe('hsl(120 72% 52%)');
  });
  it('places the dot along the bar', () => {
    expect(healthPosition(0.05)).toBe(0);
    expect(healthPosition(0.5)).toBeCloseTo(0.5);
    expect(healthPosition(0.95)).toBe(1);
  });
  it('reads out', () => {
    expect(healthText({ score: 0.82, samples: 9, label: 'Usually works' })).toBe('Usually works · 82% of starts');
  });
});
