import { describe, expect, it } from 'vitest';
import { actionsFor, queuedMessage } from './copy';
import { copyChoices } from './CopyToLocal';

const gb = (n: number) => `${(n / 1e9).toFixed(1)} GB`;

describe('copy to local storage', () => {
  it('offers the controls that fit each state', () => {
    expect(actionsFor('queued')).toEqual(['pause', 'cancel']);
    expect(actionsFor('running')).toEqual(['pause', 'cancel']);
    expect(actionsFor('paused')).toEqual(['resume', 'cancel']);
    expect(actionsFor('failed')).toEqual(['retry']);
    expect(actionsFor('cancelled')).toEqual(['retry']);
    expect(actionsFor('done')).toEqual([]);
  });

  it('says what was queued and what was skipped', () => {
    expect(queuedMessage({ batchId: '1', created: 3, bytes: 12_400_000_000, skipped: [] }, gb)).toBe('Queued 3 files (12.4 GB)');
    expect(queuedMessage({ batchId: '1', created: 1, bytes: 1e9, skipped: [{ titleId: '2', title: 'x', reason: 'already on local storage' }] }, gb)).toBe('Queued 1 file (1.0 GB); skipped 1: already on local storage');
    expect(queuedMessage({ batchId: null, created: 0, bytes: 0, skipped: [{ titleId: '2', title: 'x', reason: 'already queued' }] }, gb)).toBe('Nothing to copy: already queued');
  });

  it('menus the right choices for a movie, season, episode and show', () => {
    expect(copyChoices('movie', 'Heat', undefined, '7').map((c) => [c.key, c.fileId])).toEqual([['movie', '7']]);
    expect(copyChoices('episode', 'Pilot').map((c) => c.key)).toEqual(['episode']);
    expect(copyChoices('season', 'Season 1').map((c) => c.key)).toEqual(['season']);
    const show = copyChoices('show', 'Lost', { id: '9', title: 'Season 2' });
    expect(show.map((c) => [c.key, c.ids])).toEqual([['season', ['9']], ['show', []]]);
    expect(copyChoices('show', 'Lost').map((c) => c.key)).toEqual(['show']);
    expect(copyChoices('person', 'x')).toEqual([]);
  });
});
