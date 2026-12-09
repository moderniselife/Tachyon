import { describe, expect, it } from 'vitest';
import { noticeText, proposalText } from './languages';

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
