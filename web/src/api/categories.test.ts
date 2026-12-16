import { describe, expect, it } from 'vitest';
import { categoryHref, dayParts } from './categories';
import { shortCount } from '../components/CategorySheet';

describe('categories', () => {
  it('links and counts', () => {
    expect(categoryHref("80s")).toBe('/category/80s');
    expect(categoryHref('a b')).toBe('/category/a%20b');
    expect(shortCount(412)).toBe('412');
    expect(shortCount(1234)).toBe('1.2K');
    expect(shortCount(12_345)).toBe('12K');
  });
  it('splits a date into weekday and day', () => {
    const { dow, day } = dayParts('2026-12-17');
    expect(day).toBe('17');
    expect(dow.length).toBeGreaterThan(1);
  });
});
