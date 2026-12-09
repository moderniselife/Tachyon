import { describe, expect, it } from 'vitest';
import { durationText, emptyForm, entryName, fitSize, formBody, formFromChannel, groupByChannel, importCounts, nextNumber, reportItemText, shiftDay, timelineBlocks, validateForm, type AdminChannel, type GuideEntry } from './channels';

const chan: AdminChannel = { id: 1, number: 701, name: 'Laugh Track', logo: null, groupTitle: null, kind: 'single-show', template: {}, config: { show: 'Frasier' }, brief: null, classification: 'none', enabled: true, active: true, fillerListIds: [], allowFriendServers: false, origin: 'admin' };

describe('validateForm', () => {
  it('requires a number, a name and the kind specific field', () => {
    const f = { ...emptyForm(800), number: '0', name: ' ', kind: 'single-show' as const };
    expect(Object.keys(validateForm(f, []))).toEqual(['number', 'name', 'show']);
  });
  it('rejects a number another channel uses, but not the channel itself', () => {
    const f = { ...emptyForm(701), name: 'x' };
    expect(validateForm(f, [{ id: 1, number: 701 }]).number).toMatch(/already/);
    expect(validateForm(f, [{ id: 1, number: 701 }], 1).number).toBeUndefined();
  });
  it('checks the template JSON and the logo address', () => {
    expect(validateForm({ ...emptyForm(800), name: 'x', templateJson: '{oops' }, []).templateJson).toMatch(/not valid/);
    expect(validateForm({ ...emptyForm(800), name: 'x', templateJson: '[]' }, []).templateJson).toMatch(/object/);
    expect(validateForm({ ...emptyForm(800), name: 'x', logo: 'ftp://x' }, []).logo).toBeDefined();
    expect(validateForm({ ...emptyForm(800), name: 'x', logo: 'data:image/png;base64,AA' }, [])).toEqual({});
  });
  it('needs a brief for AI channels', () => {
    expect(validateForm({ ...emptyForm(800), name: 'x', kind: 'ai' }, []).brief).toBeDefined();
  });
});

describe('formBody', () => {
  it('round trips a single-show channel and keeps other config', () => {
    const f = formFromChannel({ ...chan, config: { show: 'Frasier', extra: 1 } });
    f.show = 'Cheers';
    const b = formBody(f, { ...chan, config: { show: 'Frasier', extra: 1 } });
    expect(b).toMatchObject({ number: 701, name: 'Laugh Track', kind: 'single-show', config: { show: 'Cheers', extra: 1 }, logo: null, brief: null });
    expect(b.template).toBeUndefined();
  });
  it('sends the parsed template for template channels', () => {
    const b = formBody({ ...emptyForm(800), name: 'A', templateJson: '{"daily": []}' });
    expect(b.template).toEqual({ daily: [] });
  });
});

describe('nextNumber', () => {
  it('skips taken numbers', () => {
    expect(nextNumber([{ number: 800 }, { number: 801 }, { number: 803 }])).toBe(802);
    expect(nextNumber([], 900)).toBe(900);
  });
});

describe('schedule helpers', () => {
  const e = (start: string, end: string, kind: GuideEntry['kind'] = 'content', title = 'Show', label = ''): GuideEntry => ({ kind, startsAt: start, endsAt: end, titleId: 1, title, label, slot: null, provisional: false, remote: null });
  it('shifts days across month ends', () => {
    expect(shiftDay('2026-12-31', 1)).toBe('2027-01-01');
    expect(shiftDay('2026-03-01', -1)).toBe('2026-02-28');
  });
  it('writes durations', () => {
    expect(durationText(20_000)).toBe('under a minute');
    expect(durationText(22 * 60_000)).toBe('22 min');
    expect(durationText(80 * 60_000)).toBe('1 h 20 min');
    expect(durationText(120 * 60_000)).toBe('2 h');
  });
  it('lays blocks out over 24 hours', () => {
    const b = timelineBlocks([e('2026-12-09T06:00:00Z', '2026-12-09T12:00:00Z'), e('2026-12-09T12:00:00Z', '2026-12-09T18:00:00Z', 'gap', '', 'flex')]);
    expect(b[0]).toMatchObject({ left: 0, width: 25, minutes: 360 });
    expect(b[1].left).toBe(25);
    expect(timelineBlocks([])).toEqual([]);
  });
  it('names entries', () => {
    expect(entryName(e('a', 'b', 'gap', '', 'missing'))).toBe('Not in the library');
    expect(entryName(e('a', 'b', 'gap'))).toBe('Off air');
    expect(entryName(e('a', 'b'))).toBe('Show');
  });
});

describe('import report helpers', () => {
  it('reads counts from a run summary and computes the match rate', () => {
    const c = importCounts({ programmes: 200, flex: 3, counts: { matched: 50, friend_server: 10, unmatched: 140 } });
    expect(c).toEqual({ matched: 50, friendServer: 10, unmatched: 140, programmes: 200, flex: 3, rate: 25 });
    expect(importCounts({ runId: 1, channels: 1, created: 1, updated: 0, skipped: 0, programmes: 0, matched: 0, friendServer: 0, unmatched: 0, flex: 0, fillerLists: 0 }).rate).toBe(0);
  });
  it('groups by channel in numeric order', () => {
    const g = groupByChannel([{ status: 'unmatched', channel: 702, channelName: 'B' }, { status: 'unmatched', channel: 2, channelName: 'A' }, { status: 'unmatched', channel: 702, channelName: 'B' }]);
    expect(g.map((x) => [x.label, x.count])).toEqual([['2 A', 1], ['702 B', 2]]);
  });
  it('describes items', () => {
    expect(reportItemText({ status: 'matched', show: 'Friends', season: 2, episode: 19, title: 'The One' })).toBe('Friends S02E19: The One');
    expect(reportItemText({ status: 'matched', title: 'The Matrix', year: 1999 })).toBe('The Matrix (1999)');
    expect(reportItemText({ status: 'unmatched', note: 'redirect to channel x' })).toBe('redirect to channel x');
  });
});

describe('fitSize', () => {
  it('shrinks large logos and leaves small ones', () => {
    expect(fitSize(1024, 512)).toEqual({ w: 256, h: 128 });
    expect(fitSize(100, 50)).toEqual({ w: 100, h: 50 });
  });
});
