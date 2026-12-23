import { describe as group, expect, it } from 'vitest';
import { describe, imported } from './Indexers';

const now = Date.UTC(2026, 11, 23, 10);
const i = { enabled: true, error: null, lastOk: null, retryAt: null, url: 'https://site.example/' };

group('describe', () => {
  it('says why one fails and when it is tried again', () => {
    expect(describe({ ...i, error: 'The site is down.', retryAt: now + 60_000 }, now)).toMatch(/^The site is down\. Trying again at .+\.$/);
    expect(describe({ ...i, error: 'The site is down', retryAt: now - 1 }, now)).toBe('The site is down.');
  });
  it('shows the address when there is nothing else to say', () => {
    expect(describe(i, now)).toBe('https://site.example/');
    expect(describe({ ...i, enabled: false, error: 'old trouble' }, now)).toBe('https://site.example/');
    expect(describe({ ...i, lastOk: now }, now)).toMatch(/^Last searched /);
  });
});

it('sums up what came from Prowlarr', () => {
  const none = { added: [], needsLogin: [], already: [], notAvailable: [] };
  expect(imported({ ...none, already: ['A'] })).toBe('Nothing new to bring over.');
  expect(imported({ ...none, added: ['A', 'B'], needsLogin: ['C'], notAvailable: ['D'] })).toBe('Added A, B. Prowlarr doesn’t give passwords out, so C is off until you type the login in. Not available here: D.');
});
