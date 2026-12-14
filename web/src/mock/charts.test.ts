import { describe, expect, it } from 'vitest';
import { mockCharts } from './charts';

describe('mock charts', () => {
  it('has a show twice, like Netflix does with seasons, so lists must key by rank', () => {
    const shows = mockCharts('US').charts[0].items;
    const ids = shows.map((i) => `${i.mediaType}-${i.tmdbId}`);
    expect(new Set(ids).size).toBeLessThan(ids.length);
    expect(new Set(shows.map((i) => `${i.rank}-${i.mediaType}-${i.tmdbId}`)).size).toBe(ids.length);
  });
});
