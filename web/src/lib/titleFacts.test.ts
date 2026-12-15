import { describe, expect, it } from 'vitest';
import { countryName, factRows, languageName, pickCertification } from './titleFacts';

describe('names', () => {
  it('turns codes into words', () => {
    expect(languageName('de', 'en')).toBe('German');
    expect(countryName('de', 'en')).toBe('Germany');
  });
  it('falls back to the code when it is not valid', () => {
    expect(languageName('!!', 'en')).toBe('!!');
    expect(countryName('zzzz', 'en')).toBe('ZZZZ');
  });
});

describe('factRows', () => {
  it('lists only what is known', () => {
    expect(factRows(undefined)).toEqual([]);
    expect(factRows({ networks: [], studios: [], countries: [] })).toEqual([]);
  });
  it('builds the lines with readable names and an IMDb link', () => {
    const rows = factRows({ status: 'Ended', networks: ['HBO'], studios: ['A', 'B'], originalLanguage: 'en', spokenLanguages: ['en', 'fr'], countries: ['US'], imdbId: 'tt0944947', tmdbId: 1399 }, 'en');
    expect(rows).toEqual([
      { label: 'Status', value: 'Ended' },
      { label: 'Network', value: 'HBO' },
      { label: 'Studios', value: 'A, B' },
      { label: 'Original language', value: 'English' },
      { label: 'Spoken languages', value: 'English, French' },
      { label: 'Country', value: 'United States' },
      { label: 'IMDb', value: 'tt0944947', href: 'https://www.imdb.com/title/tt0944947/' },
      { label: 'TMDB id', value: '1399' },
    ]);
  });
  it('skips spoken languages that only repeat the original', () => {
    expect(factRows({ originalLanguage: 'en', spokenLanguages: ['en'] }, 'en').map((r) => r.label)).toEqual(['Original language']);
  });
});

describe('pickCertification', () => {
  it('prefers the viewer’s country, then US, GB, then anything', () => {
    expect(pickCertification({ US: 'R', AU: 'MA15+' }, ['AU'])).toBe('MA15+');
    expect(pickCertification({ US: 'R', GB: '15' })).toBe('R');
    expect(pickCertification({ DE: '16' })).toBe('16');
    expect(pickCertification({})).toBeNull();
    expect(pickCertification(undefined)).toBeNull();
  });
});
