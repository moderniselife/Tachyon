import { describe, expect, it } from 'vitest';
import { AUDIENCES, audienceOf } from './audience';

describe('audience', () => {
  it('names the usual limits', () => {
    expect(audienceOf(null).label).toBe('Everyone');
    expect(audienceOf(undefined).label).toBe('Everyone');
    expect(audienceOf('PG').label).toBe('Kids');
    expect(audienceOf('PG-13').hint).toBe('PG-13 and under');
  });
  it('keeps a limit set elsewhere (by an admin) readable', () => {
    expect(audienceOf('M')).toEqual({ rating: 'M', label: 'Up to M', hint: 'M and under' });
  });
  it('offers no limit first, then stricter and stricter', () => {
    expect(AUDIENCES.map((a) => a.rating)).toEqual([null, 'PG-13', 'PG', 'G']);
  });
});
