import { describe, expect, it } from 'vitest';
import {
  emptyLibraries, emptySource, libraryBodies, libraryProblems, nextStep, prevStep, slugName, sourceBody, STEPS, suggestName, validateSource, validateTmdbKey, type LibraryDraft, type SourceDraft,
} from './setup';

const local = (over: Partial<SourceDraft> = {}): SourceDraft => ({ ...emptySource(), name: 'nas', kind: 'local', root: '/mnt/media', ...over });
const http = (over: Partial<SourceDraft> = {}): SourceDraft => ({ ...emptySource(), name: 'dav', kind: 'http', baseUrl: 'https://dav.example.com/media', ...over });

describe('wizard steps', () => {
  it('moves forward and back within bounds', () => {
    expect(STEPS[0]).toBe('account');
    expect(nextStep('account')).toBe('source');
    expect(nextStep('done')).toBe('done');
    expect(prevStep('account')).toBe('account');
    expect(prevStep('libraries')).toBe('source');
  });
});

describe('sources', () => {
  it('makes names the server accepts', () => {
    expect(slugName('My NAS (old)')).toBe('my-nas-old');
    expect(slugName('  --x__ ')).toBe('x');
    expect(slugName('a'.repeat(60))).toHaveLength(40);
  });

  it('suggests a name from the folder or the host', () => {
    expect(suggestName({ kind: 'local', root: '/mnt/Media Drive/', baseUrl: '' })).toBe('media-drive');
    expect(suggestName({ kind: 'http', root: '', baseUrl: 'https://dav.example.com/x' })).toBe('dav-example');
    expect(suggestName({ kind: 'http', root: '', baseUrl: 'not a url' })).toBe('');
  });

  it('validates a folder source', () => {
    expect(validateSource(local(), [])).toEqual({});
    expect(validateSource(local({ root: 'mnt/media' }), []).root).toMatch(/starting with \//);
    expect(validateSource(local({ name: '' }), []).name).toBeTruthy();
    expect(validateSource(local({ name: 'Bad Name' }), []).name).toMatch(/lowercase/);
    expect(validateSource(local(), ['nas']).name).toMatch(/already exists/);
    expect(validateSource(local({ name: '' }), [], false)).toEqual({});
  });

  it('validates a WebDAV source', () => {
    expect(validateSource(http(), [])).toEqual({});
    expect(validateSource(http({ baseUrl: 'dav.example.com' }), []).baseUrl).toMatch(/http/);
    expect(validateSource(http({ baseUrl: 'ftp://x' }), []).baseUrl).toBeTruthy();
  });

  it('builds the request body, leaving out what is empty', () => {
    expect(sourceBody(local({ root: ' /mnt/media ' }))).toEqual({ name: 'nas', kind: 'local', root: '/mnt/media' });
    expect(sourceBody(http())).toEqual({ name: 'dav', kind: 'http', baseUrl: 'https://dav.example.com/media' });
    expect(sourceBody(http({ user: 'me', password: 'secret' }))).toMatchObject({ user: 'me', password: 'secret' });
    expect(sourceBody(local())).not.toHaveProperty('password');
  });
});

describe('libraries', () => {
  const on = (kind: LibraryDraft['kind'], over: Partial<LibraryDraft> = {}): LibraryDraft => ({ ...emptyLibraries('nas').find((d) => d.kind === kind)!, enabled: true, ...over });

  it('offers every kind the server knows, all off', () => {
    const all = emptyLibraries('nas');
    expect(all.map((d) => d.kind)).toEqual(['movies', 'shows', 'anime', 'music', 'photos', 'books', 'courses']);
    expect(all.every((d) => !d.enabled && d.source === 'nas')).toBe(true);
    expect(libraryBodies(all)).toEqual([]);
  });

  it('builds one request per ticked library', () => {
    const bodies = libraryBodies([on('movies', { prefix: '/Movies/' }), on('shows', { prefix: 'TV' }), { ...on('music'), enabled: false }]);
    expect(bodies).toEqual([
      { name: 'Movies', kind: 'movies', rules: [{ sources: ['nas'], pathPrefixes: ['Movies'], excludePrefixes: [], all: false }] },
      { name: 'Shows', kind: 'shows', rules: [{ sources: ['nas'], pathPrefixes: ['TV'], excludePrefixes: [], all: false }] },
    ]);
    // a whole source with no folder: the source alone selects it
    expect(libraryBodies([on('photos')])[0].rules[0]).toEqual({ sources: ['nas'], pathPrefixes: [], excludePrefixes: [], all: false });
  });

  it('flags mistakes before the server is asked', () => {
    expect(libraryProblems([on('movies', { prefix: 'Movies' })], ['nas'])).toEqual([]);
    expect(libraryProblems([on('movies', { name: ' ' })], ['nas']).map((p) => p.text)).toContain('Give the library a name.');
    expect(libraryProblems([on('movies', { source: '', prefix: 'M' })], ['nas']).map((p) => p.text)).toContain('Pick a source.');
    expect(libraryProblems([on('movies', { source: '' })], []).map((p) => p.text)).toContain('Add a source first.');
    expect(libraryProblems([on('movies', { source: 'gone', prefix: 'M' })], ['nas'])[0].text).toMatch(/gone/);
    expect(libraryProblems([on('movies', { prefix: 'A' }), on('shows', { name: 'movies', prefix: 'B' })], ['nas']).some((p) => /share a name/.test(p.text))).toBe(true);
    const fight = libraryProblems([on('movies'), on('shows')], ['nas']);
    expect(fight.filter((p) => /take all of nas/.test(p.text))).toHaveLength(2);
    expect(libraryProblems([on('movies'), on('shows', { prefix: 'TV' })], ['nas'])).toEqual([]);
  });
});

describe('TMDB key', () => {
  it('is optional and checks the shape', () => {
    expect(validateTmdbKey('')).toBeNull();
    expect(validateTmdbKey('0123456789abcdef0123456789abcdef')).toBeNull();
    expect(validateTmdbKey('eyJhbGciOiJIUzI1NiJ9.eyJhdWQiOiJ4In0.c2lnbmF0dXJl')).toBeNull();
    expect(validateTmdbKey('abc')).toMatch(/does not look like/);
    expect(validateTmdbKey('has space')).toMatch(/no spaces/);
  });
});
