import { describe, expect, it } from 'vitest';
import { budgetPercent, confidenceLabel, confidenceTone, describeRules, formatUsage, nextPollMs, parseTrackHeaders, progressLabel, proposalSummary, translateTargets, type Language } from './ai';

describe('describeRules', () => {
  it('summarises a heist search', () => {
    expect(describeRules({ kind: 'movie', genres: ['Crime', 'Thriller'], yearMin: 1990, yearMax: 1999, watched: 'unwatched' })).toEqual(['Movies', 'Crime or Thriller', '1990–1999', 'Not watched yet']);
  });
  it('handles open-ended years and empty rules', () => {
    expect(describeRules({ yearMin: 2015 })).toEqual(['2015 or later']);
    expect(describeRules({ yearMax: 1980 })).toEqual(['1980 or earlier']);
    expect(describeRules({ yearMin: 1994, yearMax: 1994 })).toEqual(['1994']);
    expect(describeRules(null)).toEqual([]);
    expect(describeRules({})).toEqual([]);
  });
});

describe('track progress', () => {
  const headers = (m: Record<string, string>) => (n: string) => m[n] ?? null;
  it('reads the progress headers', () => {
    expect(parseTrackHeaders(headers({ 'x-tachyon-ai-state': 'running', 'x-tachyon-ai-progress': '0.425' }))).toEqual({ state: 'running', progress: 0.425 });
    expect(parseTrackHeaders(headers({ 'x-tachyon-ai-state': 'done', 'x-tachyon-ai-progress': '1.000' })).state).toBe('done');
    expect(parseTrackHeaders(headers({ 'x-tachyon-ai-state': 'failed', 'x-tachyon-ai-error': 'budget' }))).toEqual({ state: 'failed', progress: 0, error: 'budget' });
    expect(parseTrackHeaders(headers({}))).toEqual({ state: 'running', progress: 0 });
    expect(parseTrackHeaders(headers({ 'x-tachyon-ai-progress': '7' })).progress).toBe(1);
  });
  it('polls until done or failed, backing off', () => {
    expect(nextPollMs(undefined, 0)).toBe(2500);
    expect(nextPollMs({ state: 'running', progress: 0.2 }, 4)).toBe(4500);
    expect(nextPollMs({ state: 'running', progress: 0.2 }, 100)).toBe(8000);
    expect(nextPollMs({ state: 'done', progress: 1 }, 0)).toBeNull();
    expect(nextPollMs({ state: 'failed', progress: 0 }, 0)).toBeNull();
  });
  it('labels progress', () => {
    expect(progressLabel(undefined)).toBe('');
    expect(progressLabel({ state: 'running', progress: 0.426 })).toBe('43%');
    expect(progressLabel({ state: 'done', progress: 1 })).toBe('ready');
    expect(progressLabel({ state: 'failed', progress: 0 })).toBe('failed');
  });
});

describe('translateTargets', () => {
  const langs: Language[] = [
    { code: 'en', iso3: 'eng', name: 'English' },
    { code: 'es', iso3: 'spa', name: 'Spanish' },
    { code: 'de', iso3: 'ger', name: 'German' },
    { code: 'fr', iso3: 'fre', name: 'French' },
  ];
  it('puts the preferred language first and drops the source', () => {
    expect(translateTargets(langs, 'es', 'eng').map((l) => l.code)).toEqual(['es', 'fr', 'de']);
    expect(translateTargets(langs, null, null).map((l) => l.code)).toEqual(['en', 'fr', 'de', 'es']);
    expect(translateTargets(langs, 'en', 'en').map((l) => l.code)).toEqual(['fr', 'de', 'es']);
  });
});

describe('review queue labels', () => {
  it('describes proposals', () => {
    expect(proposalSummary({ action: 'match', titleId: 7, titleName: 'Heat' })).toBe('Link to Heat');
    expect(proposalSummary({ action: 'match', titleName: 'Breaking Bad', season: 2, episode: 5 })).toBe('Link to Breaking Bad S02E05');
    expect(proposalSummary({ action: 'create', kind: 'movie', name: 'Ronin', year: 1998 })).toBe('Create the movie Ronin (1998) and link');
    expect(proposalSummary({ action: 'create', kind: 'episode', show: { name: 'Severance', year: 2022 }, season: 1, episode: 3 })).toBe('Create Severance (2022) S01E03 and link');
    expect(proposalSummary({ action: 'none' })).toMatch(/could not tell/);
  });
  it('grades confidence', () => {
    expect(confidenceTone(0.93)).toBe('ok');
    expect(confidenceTone(0.7)).toBe('warn');
    expect(confidenceTone(0.2)).toBe('bad');
    expect(confidenceLabel(0.93)).toBe('93% sure');
    expect(confidenceLabel(0.61)).toBe('61% fairly sure');
  });
});

describe('budgets', () => {
  it('computes percentages and labels', () => {
    expect(budgetPercent(50, 200)).toBe(25);
    expect(budgetPercent(500, 200)).toBe(100);
    expect(budgetPercent(5, null)).toBe(0);
    expect(budgetPercent(5, 0)).toBe(100);
    expect(formatUsage(1234, 5000, 'tokens')).toBe('1,234 of 5,000 tokens');
    expect(formatUsage(10, null, 'audio minutes')).toBe('10 audio minutes, no limit');
  });
});
