import { describe, expect, it } from 'vitest';
import type { ChartItem } from '../api/charts';
import { chartBadge, chartRequestState } from './chartRequest';

const base: ChartItem = { rank: 1, mediaType: 'movie', tmdbId: 1, title: 'Rio', year: 2011, overview: null, poster: null, backdrop: null, titleId: null };

describe('chartRequestState', () => {
  it('offers Request when nobody has asked', () => {
    const s = chartRequestState(base);
    expect(s).toMatchObject({ requested: 'none', primary: 'Request', primaryDone: false, onList: false });
    expect(chartRequestState({ ...base, mediaType: 'tv' }).primary).toBe('Request…');
  });
  it('knows you asked already, after a reload too', () => {
    expect(chartRequestState({ ...base, requested: 'mine' })).toMatchObject({ primary: 'Requested', primaryDone: true });
    expect(chartRequestState(base, 'pending')).toMatchObject({ requested: 'mine', primaryDone: true });
  });
  it('turns into Notify me when someone else asked', () => {
    expect(chartRequestState({ ...base, requested: 'others' })).toMatchObject({ primary: 'Requested · Notify me', primaryDone: false });
    expect(chartRequestState({ ...base, requested: 'others', wanted: true })).toMatchObject({ primaryDone: true, onList: true });
    // they asked between the page loading and pressing Request
    expect(chartRequestState(base, 'watching')).toMatchObject({ requested: 'others', onList: true, primaryDone: true });
  });
  it('follows the list button', () => {
    expect(chartRequestState({ ...base, wanted: true }).status).toMatch(/On your list/);
    expect(chartRequestState({ ...base, wanted: true }, undefined, false).onList).toBe(false);
  });
  it('badges', () => {
    expect(chartBadge(base)).toBe('Not here yet');
    expect(chartBadge({ ...base, requested: 'others' })).toBe('Requested');
    expect(chartBadge({ ...base, wanted: true })).toBe('On your list');
  });
});
