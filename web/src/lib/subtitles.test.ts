import { describe, expect, it } from 'vitest';
import { ApiError } from '../api/client';
import type { PlaySubtitle } from '../api/types';
import {
  defaultSubtitleLanguage,
  isOpenSubtitlesTrack,
  pickDownloadedTrack,
  resultBadges,
  resultMeta,
  resultTitle,
  subtitleErrorMessage,
  subtitleLanguageName,
  subtitleLanguageOptions,
} from './subtitles';

const plain = { trusted: false, hearingImpaired: false, machineTranslated: false, aiTranslated: false };

const track = (index: number, title: string | null): PlaySubtitle => ({
  index,
  language: 'eng',
  title,
  codec: 'srt',
  url: `/x/${index}.vtt`,
  external: index >= 1000,
  forced: false,
  default: false,
});

describe('subtitle search language', () => {
  it('starts from the profile preference, else English', () => {
    expect(defaultSubtitleLanguage('fr')).toBe('fr');
    expect(defaultSubtitleLanguage(' PT ')).toBe('pt');
    expect(defaultSubtitleLanguage(null)).toBe('en');
    expect(defaultSubtitleLanguage('  ')).toBe('en');
  });
  it('keeps a preferred language that is not in the usual list', () => {
    expect(subtitleLanguageOptions('en')[0].code).toBe('en');
    const opts = subtitleLanguageOptions('pl');
    expect(opts[0]).toEqual({ code: 'pl', name: 'PL' });
    expect(opts.length).toBeGreaterThan(1);
    expect(subtitleLanguageName('de')).toBe('German');
    expect(subtitleLanguageName('xx')).toBe('XX');
  });
});

describe('result badges and labels', () => {
  it('lists the flags that apply, trusted first', () => {
    expect(resultBadges(plain)).toEqual([]);
    expect(resultBadges({ ...plain, machineTranslated: true, trusted: true }).map((b) => b.key)).toEqual(['trusted', 'machine']);
    expect(resultBadges({ ...plain, hearingImpaired: true, aiTranslated: true }).map((b) => b.label)).toEqual(['Hearing impaired', 'AI translated']);
  });
  it('names a release, or says it is unnamed', () => {
    expect(resultTitle({ release: ' Movie.2019.BluRay ' })).toBe('Movie.2019.BluRay');
    expect(resultTitle({ release: '  ' })).toBe('Unnamed release');
  });
  it('formats downloads and frame rate', () => {
    expect(resultMeta({ downloads: 1, fps: null })).toBe('1 download');
    expect(resultMeta({ downloads: 12400, fps: null })).toBe('12,400 downloads');
    expect(resultMeta({ downloads: 2, fps: 23.976023 })).toBe('2 downloads · 23.976 fps');
  });
});

describe('picking the downloaded track after a restart', () => {
  it('recognises OpenSubtitles tracks by index and title', () => {
    expect(isOpenSubtitlesTrack(track(2000, 'OS Movie.BluRay'))).toBe(true);
    expect(isOpenSubtitlesTrack(track(2000, 'AI subtitles'))).toBe(false);
    expect(isOpenSubtitlesTrack(track(1000, 'OS Movie'))).toBe(false);
    expect(isOpenSubtitlesTrack(track(2001, null))).toBe(false);
  });
  it('picks the new track, not one that was already there', () => {
    const before = [3, 1000, 2000];
    const after = [track(3, 'English'), track(1000, null), track(2000, 'OS Old.release'), track(2001, 'OS Movie.BluRay')];
    expect(pickDownloadedTrack(before, after)?.index).toBe(2001);
  });
  it('picks nothing when the server added no new track', () => {
    expect(pickDownloadedTrack([2000], [track(2000, 'OS Old')])).toBeUndefined();
    expect(pickDownloadedTrack([], [track(3, 'English')])).toBeUndefined();
  });
});

describe('subtitle errors', () => {
  it('explains a used-up quota and a server without subtitle search', () => {
    expect(subtitleErrorMessage(new ApiError(503, 'quota', 'Daily limit reached'))).toBe('Daily limit reached');
    expect(subtitleErrorMessage(new ApiError(503, 'quota', ''))).toMatch(/limit/);
    expect(subtitleErrorMessage(new ApiError(404, 'not_found', 'nope'))).toMatch(/not set up/);
    expect(subtitleErrorMessage(new Error('Network down'))).toBe('Network down');
    expect(subtitleErrorMessage(42)).toBe('Something went wrong.');
  });
});

describe('where a result came from', () => {
  it('names the provider, and leaves out a download count it does not give', () => {
    expect(resultMeta({ provider: 'SubDL', downloads: 0, fps: null })).toBe('SubDL');
    expect(resultMeta({ provider: 'Gestdown', downloads: 5, fps: 25 })).toBe('Gestdown · 5 downloads · 25 fps');
    expect(resultMeta({ downloads: 0, fps: null })).toBe('0 downloads');
  });
});
