import { describe, expect, it } from 'vitest';
import type { RequestHit } from '../api/requests';
import { notInLibrary } from './notInLibrary';

const hit = (tmdbId: number, over: Partial<RequestHit> = {}): RequestHit => ({ mediaType: 'movie', tmdbId, title: `T${tmdbId}`, year: 2000, overview: null, poster: null, status: 'none', titleId: null, ...over });

describe('notInLibrary', () => {
  it('drops titles the library has, however it is marked', () => {
    const out = notInLibrary([hit(1, { titleId: '7', status: 'available' }), hit(2, { titleId: '8' }), hit(3, { status: 'available' }), hit(4)], ['8']);
    expect(out.map((h) => h.tmdbId)).toEqual([4]);
  });
  it('drops a hit whose title card is already in the results', () => {
    expect(notInLibrary([hit(1, { titleId: '9', status: 'partial' })], ['9'])).toEqual([]);
  });
  it('keeps requested and partly-here titles and the order, once each', () => {
    const out = notInLibrary([hit(5, { status: 'processing' }), hit(5), hit(5, { mediaType: 'tv' }), hit(6, { mediaType: 'tv', status: 'partial', titleId: '3' })], []);
    expect(out.map((h) => `${h.mediaType}${h.tmdbId}`)).toEqual(['movie5', 'tv5', 'tv6']);
  });
});
