import { describe, expect, it } from 'vitest';
import { excludeFolder, planSuggestion, type LibrarySuggestion } from './courseSetup';
import type { AdminLibrary } from './types';

const rule = (o: Partial<AdminLibrary['rules'][number]> = {}) => ({ sources: [], pathPrefixes: [], excludePrefixes: [], all: true, ...o });
const sug: LibrarySuggestion = { kind: 'courses', name: 'Courses', source: 'drive', pathPrefix: 'misc/edu', files: 40, bytes: 1, currentLibrary: 'Movies', rules: [rule({ sources: ['drive'], pathPrefixes: ['misc/edu'], all: false })] };
const movies = (rules = [rule()]): AdminLibrary => ({ id: '1', name: 'Movies', kind: 'movies', rules, titles: 0, files: 0, bytes: 0, createdAt: '' });

describe('offering misc/edu as the first Courses library', () => {
  it('creates a courses library with the suggested rules and takes the folder out of the library that has it now', () => {
    const p = planSuggestion(sug, [movies()]);
    expect(p.create).toEqual({ name: 'Courses', kind: 'courses', rules: sug.rules });
    expect(p.update?.id).toBe('1');
    expect(p.update?.input.rules[0].excludePrefixes).toEqual(['misc/edu']);
  });
  it('leaves other libraries and rules for other sources alone, and does not repeat an exclusion', () => {
    expect(planSuggestion(sug, [movies([rule({ sources: ['other'] })])]).update).toBeNull();
    expect(planSuggestion(sug, [movies([rule({ excludePrefixes: ['/Misc/Edu/'] })])]).update).toBeNull();
    expect(planSuggestion({ ...sug, currentLibrary: null }, [movies()]).update).toBeNull();
    expect(excludeFolder([rule({ sources: ['Drive'] })], 'drive', 'misc/edu')[0].excludePrefixes).toEqual(['misc/edu']);
  });
});
