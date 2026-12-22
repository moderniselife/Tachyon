import { expect, it } from 'vitest';
import { describe } from './SearchBanner';

it('says when nothing can be found, and why', () => {
  expect(describe({ state: 'broken', message: 'Nothing found. TorrentGalaxyClone has no definition' }, false)).toEqual({
    broken: true,
    title: 'Requests can’t be found right now',
    text: 'Nothing found. TorrentGalaxyClone has no definition',
  });
});

it('keeps partial trouble to the pages that ask for it', () => {
  const d = { state: 'partial' as const, message: 'Some indexers are failing. A is down' };
  expect(describe(d, false)).toBeNull();
  expect(describe(d, true)).toMatchObject({ broken: false, text: 'A is down' });
});

it('stays away when all is well or the server is older', () => {
  expect(describe({ state: 'ok', message: null }, true)).toBeNull();
  expect(describe(undefined, true)).toBeNull();
});
