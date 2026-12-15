import { describe, expect, it } from 'vitest';
import type { MissingReport } from '../api/requests';
import { seasonLabel, seasonState } from './tmdbSeasons';

const report: MissingReport = {
  tmdbId: 1,
  seasons: [{ number: 1, name: 'Season 1', airDate: null, episodeCount: 2, haveCount: 0, wholeSeasonMissing: true, missing: [{ episode: 1, name: 'A', airDate: null, still: null }, { episode: 2, name: 'B', airDate: null, still: null }] }],
  upcoming: null,
  requested: { all: false, seasons: [2], episodes: [] },
};

describe('seasonState', () => {
  it('is empty until the report has loaded', () => {
    expect(seasonState(undefined, 1)).toEqual({ requested: false, episodes: [] });
  });
  it('lists episodes and knows what is asked for', () => {
    expect(seasonState(report, 1).episodes).toHaveLength(2);
    expect(seasonState(report, 1).requested).toBe(false);
    expect(seasonState(report, 2).requested).toBe(true);
    expect(seasonState({ ...report, requested: { all: true, seasons: [], episodes: [] } }, 1).requested).toBe(true);
  });
});

describe('seasonLabel', () => {
  it('falls back to the number', () => {
    expect(seasonLabel({ number: 3, name: null })).toBe('Season 3');
    expect(seasonLabel({ number: 3, name: ' ' })).toBe('Season 3');
    expect(seasonLabel({ number: 3, name: 'The End' })).toBe('The End');
  });
});
