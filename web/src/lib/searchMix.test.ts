import { describe, expect, it } from 'vitest';
import type { RequestHit } from '../api/requests';
import { matchScore, mixTitles, rankByMatch, requestPill } from './searchMix';

const hit = (tmdbId: number, title: string, over: Partial<RequestHit> = {}): RequestHit => ({ mediaType: 'tv', tmdbId, title, year: 2024, overview: null, poster: null, status: 'none', titleId: null, ...over });

describe('matchScore', () => {
  it('ranks exact, starts with, contains, other', () => {
    expect(matchScore('ted', 'Ted')).toBe(0);
    expect(matchScore('ted', 'Ted: The Animated Series')).toBe(1);
    expect(matchScore('ted', 'Rated')).toBe(2);
    expect(matchScore('ted', 'Teddy Bears')).toBe(1);
    expect(matchScore('ted', 'Something Else')).toBe(3);
  });
  it('ignores case, accents and punctuation', () => {
    expect(matchScore('amelie', 'Amélie')).toBe(0);
    expect(matchScore('ted the', 'Ted: The Animated Series')).toBe(1);
    expect(matchScore('', 'x')).toBe(3);
  });
});

describe('mixTitles', () => {
  it('puts an exact request above loose library matches, and library first on equal scores', () => {
    const lib = [{ title: 'Ted Lasso' }, { title: 'Bill and Ted' }, { title: 'Ted' }];
    const out = mixTitles(lib, [hit(1, 'Ted'), hit(2, 'Ted: The Animated Series')], 'ted');
    expect(out.map((m) => (m.type === 'library' ? `L:${m.item.title}` : `R:${m.hit.title}`))).toEqual(['L:Ted', 'R:Ted', 'L:Ted Lasso', 'R:Ted: The Animated Series', 'L:Bill and Ted']);
  });
  it('keeps the incoming order when nothing matches better', () => {
    expect(rankByMatch(['b', 'a', 'c'], 'zzz', (x) => x)).toEqual(['b', 'a', 'c']);
  });
});

describe('requestPill', () => {
  it('says Requested once someone has asked', () => {
    expect(requestPill('pending')).toBe('requested');
    expect(requestPill('processing')).toBe('requested');
    expect(requestPill('none')).toBe('request');
    expect(requestPill(null)).toBe('request');
  });
});
