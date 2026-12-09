import { describe, expect, it } from 'vitest';
import { foreignMissingNote, isRequested, missingParts, requestParts, type MissingReport } from './requests';

const ep = (episode: number) => ({ episode, name: null, airDate: null, still: null });
const report: MissingReport = {
  tmdbId: 1,
  upcoming: null,
  requested: { all: false, seasons: [], episodes: [{ season: 1, episode: 3 }] },
  seasons: [
    { number: 1, name: null, airDate: null, episodeCount: 4, haveCount: 2, wholeSeasonMissing: false, missing: [ep(3), ep(4)] },
    { number: 2, name: null, airDate: null, episodeCount: 2, haveCount: 0, wholeSeasonMissing: true, missing: [ep(1), ep(2)] },
  ],
};

describe('missing seasons and episodes', () => {
  it('asks for whole seasons that are absent and single episodes otherwise, skipping what is requested', () => {
    expect(missingParts(report)).toEqual({ seasons: [2], episodes: [{ season: 1, episode: 4 }] });
    expect(missingParts({ ...report, requested: { all: false, seasons: [2], episodes: [] } }).seasons).toEqual([]);
    expect(missingParts({ ...report, requested: { all: true, seasons: [], episodes: [] } })).toEqual({ seasons: [], episodes: [] });
  });
  it('knows what a request covers', () => {
    expect(isRequested(report.requested, 1, 3)).toBe(true);
    expect(isRequested(report.requested, 1, 4)).toBe(false);
    expect(isRequested({ all: false, seasons: [2], episodes: [] }, 2, 1)).toBe(true);
  });
  it('words a request', () => {
    expect(requestParts({ mediaType: 'tv', seasons: null, episodes: null })).toBe('All seasons');
    expect(requestParts({ mediaType: 'tv', seasons: [2, 3], episodes: [{ season: 1, episode: 4 }] })).toBe('Seasons 2, 3 and episode S1E4');
    expect(requestParts({ mediaType: 'movie', seasons: null })).toBe('');
  });
});

describe('foreignMissingNote', () => {
  const mep = (episode: number, reason?: string) => ({ episode, name: null, airDate: null, still: null, ...(reason ? { reason } : {}) });
  it('counts the missing episodes the library has in another language', () => {
    const seasons = [
      { number: 1, name: null, airDate: null, episodeCount: 3, haveCount: 0, wholeSeasonMissing: true, missing: [mep(1, 'Only in German'), mep(2, 'Only in German'), mep(3)] },
      { number: 2, name: null, airDate: null, episodeCount: 1, haveCount: 0, wholeSeasonMissing: true, missing: [mep(1, 'Only in French')] },
    ];
    expect(foreignMissingNote({ seasons })).toBe('2 episodes only in German, 1 episode only in French');
    expect(foreignMissingNote({ seasons: [{ ...seasons[0], missing: [mep(3)] }] })).toBeNull();
  });
});
