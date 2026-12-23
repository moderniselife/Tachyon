import { describe, expect, it } from 'vitest';
import { actionsFor, cacheStateLabel, cacheTone, comingNext, gbFromInput, keepAction, limitParts, queuedMessage, type CopyJob } from './copy';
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

describe('the automatic cache settings', () => {
  it('reads a size limit as typed, in GB for the server', () => {
    expect(gbFromInput('10', 'TB')).toBe(10_000);
    expect(gbFromInput(' 250 ', 'GB')).toBe(250);
    expect(gbFromInput('1.5', 'TB')).toBe(1500);
    expect(gbFromInput('', 'TB')).toBeNull();
    expect(gbFromInput('0', 'GB')).toBeNull();
    expect(gbFromInput('lots', 'GB')).toBe('bad');
    expect(gbFromInput('-3', 'GB')).toBe('bad');
  });

  it('shows a saved limit in the unit it reads best in', () => {
    expect(limitParts(10_000)).toEqual({ value: '10', unit: 'TB' });
    expect(limitParts(1500)).toEqual({ value: '1.5', unit: 'TB' });
    expect(limitParts(250)).toEqual({ value: '250', unit: 'GB' });
    expect(limitParts(1234)).toEqual({ value: '1234', unit: 'GB' });
    expect(limitParts(null)).toEqual({ value: '', unit: 'TB' });
  });

  it('tells a disk that is running low from a cache that is just full', () => {
    expect(cacheTone('diskLow')).toBe('bad');
    expect(cacheTone('full')).toBe('warn');
    expect(cacheTone('filling')).toBe('accent');
    expect(cacheTone('off')).toBe('muted');
    expect(cacheStateLabel('diskLow')).toBe('Disk low, paused');
    expect(cacheStateLabel(undefined)).toBe('Off');
  });

  it('offers Keep on a cached copy and Don\'t keep on a kept one', () => {
    expect(keepAction('cached')).toEqual({ label: 'Keep', kept: true });
    expect(keepAction('kept')).toEqual({ label: "Don't keep", kept: false });
  });

  it('lists what the cache copies next, running first and then by score', () => {
    const job = (id: string, over: Partial<CopyJob>): CopyJob => ({
      id, batchId: null, titleId: id, label: id, source: 'dav', sourcePath: '', destination: 'disk', destPath: '', status: 'queued',
      bytesTotal: 1, bytesDone: 0, progress: 0, attempts: 0, error: null, note: null, kind: 'cached', reason: '', score: 0,
      createdAt: '', startedAt: null, finishedAt: null, ...over,
    });
    const jobs = [
      job('rec', { score: 40, reason: 'Recommended for Joe' }),
      job('next', { score: 90, reason: 'Next up for Joe' }),
      job('now', { score: 10, status: 'running' }),
      job('hand', { kind: 'kept', score: 0 }),
      job('done', { status: 'done', score: 99 }),
    ];
    expect(comingNext(jobs).map((j) => j.id)).toEqual(['now', 'next', 'rec']);
    expect(comingNext(jobs, 2).map((j) => j.id)).toEqual(['now', 'next']);
    expect(comingNext([job('old', { kind: undefined })])).toEqual([]);
  });
});
