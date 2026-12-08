import { describe, expect, it } from 'vitest';
import { blankForm, formFromRules, parseList, rulesFromForm, shift } from './collections';

describe('collection rules form', () => {
  it('parses lists without blanks or repeats', () => {
    expect(parseList('Drama, drama,, Comedy\nCrime ')).toEqual(['Drama', 'Comedy', 'Crime']);
    expect(parseList('  ')).toEqual([]);
  });
  it('leaves blank fields out', () => {
    expect(rulesFromForm(blankForm)).toEqual({});
    expect(rulesFromForm({ ...blankForm, genres: 'Sci-Fi, Drama', yearMin: '1990', ratingMin: '7.5', kind: 'movie', sort: 'rating', watched: 'unwatched', titleRegex: ' ^the ' })).toEqual({
      genres: ['Sci-Fi', 'Drama'], yearMin: 1990, ratingMin: 7.5, kind: 'movie', sort: 'rating', watched: 'unwatched', titleRegex: '^the',
    });
    expect(rulesFromForm({ ...blankForm, yearMin: 'abc', limit: '0' })).toEqual({ limit: 0 });
  });
  it('round-trips', () => {
    const r = { library: 3, genres: ['A'], addedWithinDays: 30, sort: 'added' };
    expect(rulesFromForm(formFromRules(r))).toEqual(r);
  });
  it('moves entries in the home order', () => {
    expect(shift(['a', 'b', 'c'], 'b', -1)).toEqual(['b', 'a', 'c']);
    expect(shift(['a', 'b', 'c'], 'c', 1)).toEqual(['a', 'b', 'c']);
    expect(shift(['a', 'b'], 'x', 1)).toEqual(['a', 'b']);
  });
});
