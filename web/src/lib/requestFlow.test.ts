import { skippable } from '../api/requests';
import { describe, expect, it } from 'vitest';
import { ago, bulkActions, checkTemplate, declineBody, episodesLine, etaText, isMoving, lifecycleOf, parseSeasons, progressLine, quotaLines, quotaText, requestChip, unreadBadge, type RequestProgress } from './requestFlow';

const q = (limit: number, days: number, used: number) => ({ limit, days, used, remaining: Math.max(0, limit - used), restricted: used >= limit });

describe('request lifecycle', () => {
  it('names the stages like Seerr', () => {
    expect(lifecycleOf('pending')).toBe('pending');
    expect(lifecycleOf('approved')).toBe('approved');
    expect(lifecycleOf('sent')).toBe('processing');
    expect(lifecycleOf('searching', true)).toBe('partial');
    expect(lifecycleOf('failed')).toBe('failed');
  });
  it('builds chips with the requester for managers', () => {
    expect(requestChip({ lifecycle: 'pending', requestedBy: 'ann' })).toBe('Requested by ann · Waiting for approval');
    expect(requestChip({ lifecycle: 'approved', mine: true })).toBe('You requested this · Approved');
    expect(requestChip({ lifecycle: 'available' })).toBe('Available');
  });
  it('allows only what makes sense for the whole selection', () => {
    expect(bulkActions([])).toEqual({ approve: false, decline: false, retry: false });
    expect(bulkActions([{ status: 'pending' }, { status: 'declined' }])).toEqual({ approve: true, decline: false, retry: false });
    expect(bulkActions([{ status: 'failed', canRetry: true }])).toEqual({ approve: false, decline: true, retry: true });
  });
  it('sends a reason only when there is one', () => {
    expect(declineBody('  ')).toEqual({});
    expect(declineBody(' Too many ')).toEqual({ reason: 'Too many' });
  });
});

describe('quotas', () => {
  it('reads like Seerr', () => {
    expect(quotaText('movie', q(5, 7, 3))).toBe('2 of 5 movie requests left this week');
    expect(quotaText('tv', q(3, 30, 3))).toBe('0 of 3 season requests left this month');
    expect(quotaText('movie', q(2, 10, 0))).toBe('2 of 2 movie requests left in 10 days');
    expect(quotaLines({ movie: q(1, 1, 0), tv: null })).toEqual(['1 of 1 movie requests left today']);
    expect(quotaLines(undefined)).toEqual([]);
  });
});

describe('editing seasons', () => {
  it('parses a list and refuses anything else', () => {
    expect(parseSeasons('3, 1 2,2')).toEqual([1, 2, 3]);
    expect(parseSeasons('')).toBeNull();
    expect(parseSeasons('1, two')).toBeNull();
  });
});

describe('notifications', () => {
  it('shows a short unread badge', () => {
    expect([0, 3, 10, 120].map(unreadBadge)).toEqual(['', '3', '9+', '9+']);
  });
  it('says how long ago', () => {
    const now = Date.parse('2026-12-09T12:00:00Z');
    expect(ago('2026-12-09T11:59:40Z', now)).toBe('just now');
    expect(ago('2026-12-09T11:55:00Z', now)).toBe('5 min ago');
    expect(ago('2026-12-09T09:00:00Z', now)).toBe('3 h ago');
    expect(ago('2026-12-07T12:00:00Z', now)).toBe('2 d ago');
  });
  it('checks a webhook template the way the server does', () => {
    expect(checkTemplate('{"s": "{{subject}}", "{{media}}": {"id": "{{media_tmdbid}}"}}')).toBeNull();
    expect(checkTemplate('{"s": {{subject}}')).not.toBeNull();
  });
});

describe('download progress', () => {
  const p = (o: Partial<RequestProgress>): RequestProgress => ({ state: 'downloading', label: 'Downloading', ...o });
  it('says what a download is doing in one line', () => {
    expect(progressLine(p({ percent: 40.4, speedBps: 20_000_000, etaSecs: 120 }))).toBe('Downloading · 40% · 20 MB/s · 2 min left');
    expect(progressLine(p({ state: 'queued', label: 'Queued at Real-Debrid', percent: 0 }))).toBe('Queued at Real-Debrid');
    expect(progressLine(p({ state: 'copying', label: 'Ready at Real-Debrid, adding it to the library', percent: 100 }))).toBe('Ready at Real-Debrid, adding it to the library');
    expect(progressLine(p({ percent: 5, speedBps: 800_000 }))).toBe('Downloading · 5% · 800 KB/s');
  });
  it('words the time left', () => {
    expect(etaText(20)).toBe('under a minute left');
    expect(etaText(3600)).toBe('1 h left');
    expect(etaText(4500)).toBe('1 h 15 min left');
  });
  it('counts episodes in, only when the server says', () => {
    expect(episodesLine(p({ episodes: { done: 3, total: 10 } }))).toBe('3 of 10 episodes in');
    expect(episodesLine(p({}))).toBeNull();
  });
  it('keeps refreshing only while something is on its way', () => {
    expect(isMoving([{ progress: p({}) }, { progress: null }])).toBe(true);
    expect(isMoving([{ progress: p({ state: 'searching', label: 'Looking for a release' }) }, {}])).toBe(false);
    expect(isMoving(undefined)).toBe(false);
  });
});

describe('skip the queue', () => {
  const r = (o: object) => skippable({ backend: 'native', status: 'sent', detail: null, progress: null, ...o } as Parameters<typeof skippable>[0]);
  it('is offered only when there is something to skip', () => {
    expect(r({ progress: { state: 'queued', label: 'Queued at TorBox', canSkipQueue: true } })).toBe(true);
    expect(r({ progress: { state: 'downloading', label: 'Downloading, no seeders' } })).toBe(false);
    expect(r({ status: 'approved' })).toBe(true);
    expect(r({ status: 'approved', progress: { state: 'waiting', label: 'Waiting for it to air' } })).toBe(false);
    expect(r({ status: 'available' })).toBe(false);
  });
});
