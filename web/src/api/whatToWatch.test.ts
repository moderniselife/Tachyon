import { describe, expect, it } from 'vitest';
import { loosenedLine, NO_ANSWERS, timeOptions, toParams, window4, type WhatPick } from './whatToWatch';

const pick = (id: string): WhatPick => ({ id, kind: 'movie', title: id, year: null, badge: null, art: { poster: null, backdrop: null, thumb: null, bg: '#000', ink: '#fff' }, meta: '', progress: null, playable: true, reason: 'r' });

describe('what to watch answers', () => {
  it('sends only what was answered', () => {
    expect(toParams(NO_ANSWERS)).toEqual({ kind: undefined, mood: undefined, time: undefined, audience: undefined, like: undefined, exclude: undefined });
    expect(toParams({ kind: 'movie', mood: 'cozy', time: 'quick', who: 'family', like: ['1', '2'], exclude: ['3'] })).toEqual({ kind: 'movie', mood: 'cozy', time: 'quick', audience: 'family', like: '1,2', exclude: '3' });
  });

  it('offers times that fit a film, a show or either', () => {
    expect(timeOptions('movie').map((o) => o.name)).toEqual(['Under 90 minutes', 'A full film', 'No limit']);
    expect(timeOptions('show').map((o) => o.id)).toEqual(['quick', 'weekend', 'long', null]);
    expect(timeOptions(null).map((o) => o.id)).toEqual(['quick', 'weekend', null]);
  });

  it('moves through the picks for "Something else" and wraps around', () => {
    const picks = ['a', 'b', 'c', 'd', 'e', 'f'].map(pick);
    expect(window4(picks, 0).big?.id).toBe('a');
    expect(window4(picks, 0).more.map((p) => p.id)).toEqual(['b', 'c', 'd', 'e']);
    expect(window4(picks, 5).big?.id).toBe('f');
    expect(window4(picks, 5).more.map((p) => p.id)).toEqual(['a', 'b', 'c', 'd']);
    expect(window4(picks, 6).big?.id).toBe('a');
    expect(window4(picks.slice(0, 2), 1).more.map((p) => p.id)).toEqual(['a']);
    expect(window4([], 3)).toEqual({ big: null, more: [] });
  });

  it('says what was set aside', () => {
    expect(loosenedLine([])).toBeNull();
    expect(loosenedLine(['time'])).toBe('Nothing fit that exactly, so I set aside the time.');
    expect(loosenedLine(['time', 'mood'])).toBe('Nothing fit that exactly, so I set aside the time and the mood.');
  });
});
