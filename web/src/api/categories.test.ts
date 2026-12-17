import { describe, expect, it } from 'vitest';
import { pageLine, categoryHref, dayParts } from './categories';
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

describe('pageLine', () => {
  it('says what the library has and what could be asked for, as the design does', () => {
    expect(pageLine({ description: 'Crews and vaults.', libraryCount: 6311, requestCount: 7122, toRequest: [{}] }))
      .toBe('Crews and vaults. 6,311 in your library, 7,122 more you can ask for.');
  });
  it('leaves out the asks when there is nothing to ask for', () => {
    expect(pageLine({ description: 'Crews.', libraryCount: 42, requestCount: 10, toRequest: [] })).toBe('Crews. 42 in your library.');
  });
});
