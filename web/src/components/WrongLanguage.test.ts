import { describe, expect, it } from 'vitest';
import { wrongLanguageSummary } from './WrongLanguage';

describe('wrongLanguageSummary', () => {
  it('says what was marked and what happened to the request', () => {
    expect(wrongLanguageSummary({ marked: 8, hidden: true, request: { made: true, status: 'approved' } }, 'season 2'))
      .toBe('Marked season 2 as the wrong language and hid it. The English version was requested.');
    expect(wrongLanguageSummary({ marked: 1, hidden: true, request: { made: true, status: 'pending' } }, 'this film'))
      .toContain('waiting for approval');
    expect(wrongLanguageSummary({ marked: 1, hidden: false, request: { made: false, why: 'Your account can’t make requests.' } }, 'this episode'))
      .toBe('Marked this episode as the wrong language. Your account can’t make requests.');
    expect(wrongLanguageSummary({ marked: 0, hidden: false, request: null }, 'the whole show')).toBe('Nothing in the whole show was available to mark.');
  });
});
