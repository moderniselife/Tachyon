import { beforeEach, describe, expect, it } from 'vitest';
import type { Library } from '../api/types';
import { defaultPins, fitCount, groupLibraries, loadPins, pinKey, resolvePins, savePins, togglePin } from './navPins';

const lib = (id: string, kind: Library['kind']): Library => ({ id, name: id, kind, count: 1, countLabel: '1' });
const libs = [lib('s1', 'shows'), lib('m1', 'movies'), lib('m2', 'movies'), lib('mu', 'music'), lib('p', 'photos'), lib('s2', 'shows')];

describe('fitCount', () => {
  it('counts the leading items that fit, gaps included', () => {
    expect(fitCount([100, 100, 100], 320, 10)).toBe(2);
    expect(fitCount([100, 100, 100], 330, 10)).toBe(3);
    expect(fitCount([100], 50, 0)).toBe(0);
    expect(fitCount([], 500)).toBe(0);
    expect(fitCount([50, 50], -20)).toBe(0);
  });
  it('stops at the first item that does not fit', () => {
    expect(fitCount([50, 400, 10], 200)).toBe(1);
  });
});

describe('pins', () => {
  beforeEach(() => window.localStorage.clear());
  it('defaults to the first library of each kind plus Live TV', () => {
    expect(defaultPins(libs, true)).toEqual(['s1', 'm1', 'mu', 'live']);
    expect(defaultPins(libs, false)).toEqual(['s1', 'm1', 'mu']);
  });
  it('groups by type in a fixed order, keeping library order', () => {
    expect(groupLibraries(libs).map((g) => [g.id, g.libraries.map((l) => l.id)])).toEqual([['movies', ['m1', 'm2']], ['shows', ['s1', 's2']], ['music', ['mu']], ['other', ['p']]]);
  });
  it('toggles and saves per profile', () => {
    expect(togglePin(['a'], 'b')).toEqual(['a', 'b']);
    expect(togglePin(['a', 'b'], 'a')).toEqual(['b']);
    savePins('p1', ['m2']);
    expect(loadPins('p1')).toEqual(['m2']);
    expect(loadPins('p2')).toBeNull();
    expect(window.localStorage.getItem(pinKey('p1'))).toBe('["m2"]');
  });
  it('drops stale ids and falls back to defaults when nothing is saved', () => {
    expect(resolvePins(['gone', 'm2', 'live', 'm2'], libs, false)).toEqual(['m2']);
    expect(resolvePins(['live', 'm2'], libs, true)).toEqual(['live', 'm2']);
    expect(resolvePins(null, libs, false)).toEqual(['s1', 'm1', 'mu']);
    expect(resolvePins([], libs, true)).toEqual([]);
  });
});
