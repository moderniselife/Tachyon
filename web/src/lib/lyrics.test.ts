import { describe, expect, it } from 'vitest';
import { activeLine } from './lyrics';

describe('activeLine', () => {
  const lines = [{ ms: 500, text: 'a' }, { ms: 1000, text: 'b' }, { ms: 1000, text: 'c' }, { ms: 4000, text: 'd' }];
  it('is -1 before the first line', () => expect(activeLine(lines, 0)).toBe(-1));
  it('picks the last line that started', () => {
    expect(activeLine(lines, 500)).toBe(0);
    expect(activeLine(lines, 2500)).toBe(2);
    expect(activeLine(lines, 99_000)).toBe(3);
  });
  it('handles no lines', () => expect(activeLine([], 10)).toBe(-1));
});
