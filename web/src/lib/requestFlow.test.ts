import { describe, expect, it } from 'vitest';
import { ago, bulkActions, checkTemplate, declineBody, lifecycleOf, parseSeasons, quotaLines, quotaText, requestChip, unreadBadge } from './requestFlow';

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
