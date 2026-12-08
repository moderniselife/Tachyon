import { describe, expect, it } from 'vitest';
import { moved } from './musicPlaylists';

describe('moved', () => {
  it('moves an entry up and down', () => {
    expect(moved(['a', 'b', 'c'], 2, 0)).toEqual(['c', 'a', 'b']);
    expect(moved(['a', 'b', 'c'], 0, 1)).toEqual(['b', 'a', 'c']);
  });
  it('leaves the order alone for bad indexes', () => {
    const ids = ['a', 'b'];
    expect(moved(ids, 0, 0)).toBe(ids);
    expect(moved(ids, -1, 1)).toBe(ids);
    expect(moved(ids, 0, 5)).toBe(ids);
  });
});
