import { describe, expect, it } from 'vitest';
import { canRequest, hiddenSummary, hidingDraftState, noticeText, proposalText, ruleFor, setLibraryMode, toggleCode, type HidingConfig } from './languages';

describe('languages', () => {
  it('words the title notice', () => {
    expect(noticeText({ found: ['German'], preferred: ['English'] }, 'movie')).toEqual({ what: 'This copy is German audio', action: 'Find an English copy' });
    expect(noticeText({ found: ['French', 'German'], preferred: ['English'] }, 'show').what).toBe('Some of these episodes are French and German audio');
  });
  it('describes a proposed release', () => {
    expect(proposalText({ label: 'S01', title: 'Show.S01.1080p', size: 14_200_000_000, seeders: 40 })).toBe('Show.S01.1080p · 14.2 GB · 40 seeders');
    expect(proposalText({ label: 'Movie', title: 'M', size: 500_000_000, seeders: 1 })).toBe('M · 500 MB · 1 seeder');
  });
});

const saved: HidingConfig = {
  enabled: false,
  preferred: ['en'],
  anime: 'any',
  animeLanguages: ['ja', 'en'],
  libraries: {},
  whenReplaced: 'keep',
  languages: [],
  libraryList: [],
  counts: { episodes: 0, films: 0, shows: 0, unknown: 0, exempt: 0, pending: 0 },
};
const draft = (over: Partial<Pick<HidingConfig, 'enabled' | 'anime' | 'animeLanguages' | 'libraries' | 'whenReplaced'>> = {}) => ({ enabled: saved.enabled, anime: saved.anime, animeLanguages: saved.animeLanguages, libraries: saved.libraries, whenReplaced: saved.whenReplaced, ...over });

describe('language hiding settings', () => {
  it('summarises what is hidden', () => {
    expect(hiddenSummary({ episodes: 312, films: 41, shows: 0 })).toBe('312 episodes hidden, 41 films hidden');
    expect(hiddenSummary({ episodes: 1, films: 1, shows: 2 })).toBe('1 episode hidden, 1 film hidden, 2 shows hidden');
    expect(hiddenSummary({ episodes: 0, films: 0, shows: 0 })).toBe('Nothing is hidden');
  });
  it('toggles language codes', () => {
    expect(toggleCode(['ja'], 'en', true)).toEqual(['ja', 'en']);
    expect(toggleCode(['ja', 'en'], 'ja', false)).toEqual(['en']);
    expect(toggleCode(['en'], 'en', true)).toEqual(['en']);
  });
  it('keeps library rules sparse', () => {
    expect(ruleFor({}, '3')).toEqual({ mode: 'default', languages: [] });
    const exempt = setLibraryMode({}, '3', 'exempt', ['en']);
    expect(exempt).toEqual({ '3': { mode: 'exempt', languages: [] } });
    const custom = setLibraryMode(exempt, '3', 'custom', ['en']);
    expect(custom['3']).toEqual({ mode: 'custom', languages: ['en'] });
    expect(setLibraryMode(custom, '3', 'default', ['en'])).toEqual({});
  });
  it('knows when the form can be saved', () => {
    expect(hidingDraftState(saved, draft())).toEqual({ dirty: false, valid: true, problem: null });
    expect(hidingDraftState(saved, draft({ enabled: true })).dirty).toBe(true);
    expect(hidingDraftState(saved, draft({ anime: 'only', animeLanguages: [] }))).toMatchObject({ valid: false, problem: 'Pick at least one language for anime.' });
    expect(hidingDraftState(saved, draft({ libraries: { '4': { mode: 'custom', languages: [] } } })).valid).toBe(false);
  });
  it('only offers Request English for titles TMDB knows', () => {
    expect(canRequest({ tmdbId: 12 })).toBe(true);
    expect(canRequest({ tmdbId: null })).toBe(false);
  });
});
