import { describe as group, expect, it } from 'vitest';
import { describe, type Torrent } from './Downloads';
import { asks } from './PrivateTrackers';

const t: Torrent = { hash: 'a', name: 'Film', state: 'seeding', error: null, private: true, size: 2e9, done: 2e9, finished: true, ratio: 0.4, seededSecs: 7200, need: { ratio: 1, minutes: 4320, both: false }, needMet: false, leaving: false, downBps: 0, upBps: 5e5, peers: 1 };

group('describe', () => {
  it('says what a private torrent still owes', () => {
    expect(describe(t)).toBe('Seeding · 2.0 GB · ↓ 0 B/s · ↑ 500.0 KB/s · 1 peer · ratio 0.40 · still needs ratio 1 or 2 of 72 hours');
    expect(describe({ ...t, need: { ...t.need!, both: true } })).toContain('ratio 1 and 2 of 72 hours');
    expect(describe({ ...t, needMet: true, leaving: true })).toMatch(/^Seeding, then removed.*requirement met$/);
  });
  it('leaves speeds out when nothing moves, and shows errors', () => {
    expect(describe({ ...t, state: 'error', error: 'disk gone', need: null })).toBe('Error: disk gone · 2.0 GB · ratio 0.40');
    expect(describe({ ...t, state: 'paused', finished: false, done: 1e9, need: null })).toBe('Paused · 1.0 GB of 2.0 GB · ratio 0.40');
  });
});

group('asks', () => {
  it('puts a tracker’s rules in words', () => {
    expect(asks({ ratio: 1, hours: 72, both: false })).toBe('seeds to ratio 1 or 72 hours');
    expect(asks({ ratio: 1, hours: 72, both: true })).toBe('seeds to ratio 1 and 72 hours');
    expect(asks({ ratio: null, hours: null, both: true })).toContain('as long as SchroDrive');
  });
});
