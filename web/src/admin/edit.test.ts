import { describe, expect, it } from 'vitest';
import { ApiError } from '../api/client';
import { diffPatch, draftErrors, draftOf, duplicateOf, editableFields, planSave, reasonLabel, splitList, type EditView } from './edit';
import { handleEdit } from '../mock/edit';

const view = (over: Partial<EditView> = {}): EditView => ({
  id: '7', kind: 'movie', title: 'Heat', sortTitle: 'heat', originalTitle: null, year: 1995, overview: 'A crew.', tagline: null, genres: ['Crime', 'Drama'], contentRating: 'R',
  studios: [], poster: null, backdrop: null, logo: null, tmdbId: 949, imdbId: 'tt0113277', tvdbId: null, lockedFields: [],
  match: { matched: true, source: 'auto', confidence: 0.95, needsReview: false, reason: null, nfo: false }, files: 1, tmdbConfigured: true, ...over,
});

describe('editing helpers', () => {
  it('splits and de-duplicates comma lists', () => {
    expect(splitList('Crime, drama,\nCRIME , ')).toEqual(['Crime', 'drama']);
  });

  it('sends only what changed, with empty text as null', () => {
    const v = view();
    const d = draftOf(v);
    expect(diffPatch(v, d)).toEqual({});
    expect(diffPatch(v, { ...d, title: ' Heat (Director\'s) ', tagline: '', overview: '', year: '1996', genres: 'Crime, Thriller' })).toEqual({
      title: "Heat (Director's)", overview: null, year: 1996, genres: ['Crime', 'Thriller'],
    });
    // an unchanged empty tagline is not sent, an emptied genre list is
    expect(diffPatch(v, { ...d, genres: '' })).toEqual({ genres: [] });
    // TMDB id cannot be cleared here (that is unmatch)
    expect(diffPatch(v, { ...d, tmdbId: '' })).toEqual({});
    expect(diffPatch(v, { ...d, tmdbId: '603' })).toEqual({ tmdbId: 603 });
  });

  it('validates like the server', () => {
    const d = draftOf(view());
    expect(draftErrors(d, 'movie')).toEqual({});
    expect(draftErrors({ ...d, title: ' ', year: '1500', imdbId: '12', tvdbId: 'x' }, 'movie')).toEqual({
      title: 'A title is required.', year: 'Use a year between 1850 and 2200.', imdbId: 'Looks like tt0133093.', tvdbId: 'Use a whole number.',
    });
  });

  it('plans a save: changed fields lock, switched-off locks release, new locks are sent', () => {
    const v = view({ lockedFields: ['overview', 'tagline'] });
    const d = { ...draftOf(v), title: 'Heat 2', genres: 'Crime' };
    // title and genres changed (locked by the server); overview stays locked; tagline unlocked by hand;
    // contentRating newly locked without a change; genres changed but kept unlocked.
    const plan = planSave(v, d, { tagline: false, contentRating: true, genres: false });
    expect(plan.patch).toEqual({ title: 'Heat 2', genres: ['Crime'], contentRating: 'R' });
    expect(plan.unlock.sort()).toEqual(['genres', 'tagline']);
    // nothing touched: nothing to do
    expect(planSave(v, draftOf(v), {})).toEqual({ patch: {}, unlock: [] });
  });

  it('episodes only edit title, overview and poster', () => {
    expect(editableFields('episode')).toEqual(['title', 'overview', 'poster']);
    expect(editableFields('movie')).toContain('tmdbId');
  });

  it('describes review reasons', () => {
    expect(reasonLabel('unmatched', null)).toBe('No match found');
    expect(reasonLabel('low-confidence', 0.65)).toBe('Unsure match (65%)');
  });

  it('finds the title a TMDB match clashes with', () => {
    expect(duplicateOf(new ApiError(409, 'duplicate_match', 'x', { titleId: '12' }))).toBe('12');
    expect(duplicateOf(new ApiError(409, 'conflict', 'x'))).toBeNull();
    expect(duplicateOf(new Error('x'))).toBeNull();
  });
});

describe('mock edit API', () => {
  const call = (method: string, path: string, body?: unknown, q = '') => handleEdit(method, path, new URLSearchParams(q), body);

  it('edits, locks and unlocks', () => {
    const r = call('PATCH', '/admin/titles/arrival', { title: 'Arrival (mine)', year: 2021 }) as { status: number; body: EditView };
    expect(r.status).toBe(200);
    expect(r.body.title).toBe('Arrival (mine)');
    expect(r.body.lockedFields).toEqual(expect.arrayContaining(['title', 'year']));
    const u = call('POST', '/admin/titles/arrival/unlock', { fields: ['all'] }) as { body: EditView };
    expect(u.body.lockedFields).toEqual([]);
    expect((call('PATCH', '/admin/titles/arrival', { year: 1200 }) as { status: number }).status).toBe(400);
  });

  it('lists titles that need a match and takes them off when fixed', () => {
    const list = call('GET', '/admin/review/matches') as { body: { total: number; items: { titleId: string; reason: string }[] } };
    expect(list.body.total).toBeGreaterThan(0);
    const first = list.body.items[0];
    const s = call('GET', `/admin/titles/${first.titleId}/match/search`, undefined, 'q=the') as { body: { results: { tmdbId: number }[] } };
    expect(s.body.results.length).toBeGreaterThan(0);
    const fixed = call('POST', `/admin/titles/${first.titleId}/match`, { tmdbId: s.body.results[0].tmdbId }) as { body: EditView };
    expect(fixed.body.match.matched).toBe(true);
    const after = call('GET', '/admin/review/matches') as { body: { total: number } };
    expect(after.body.total).toBe(list.body.total - 1);
  });
});
