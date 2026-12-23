import { describe, expect, it } from 'vitest';
import { namesLine, summaryLine, whereLine } from './playbackErrors';
import type { PlaybackErrorGroup } from './types';

const g = (over: Partial<PlaybackErrorGroup>): PlaybackErrorGroup => ({
  key: 'k', class: 'source', classLabel: 'Source problem', code: 'channel_unavailable', message: 'm', kinds: ['channel'], count: 3, subjectCount: 3,
  subjects: [{ kind: 'channel', id: '1', name: 'Lucky Dog', count: 1 }, { kind: 'channel', id: '2', name: 'Panico', count: 2 }], clients: [], firstAt: '', lastAt: '', ...over,
});

describe('playback errors page', () => {
  it('says where an error happened', () => {
    expect(whereLine(g({}))).toBe('3 channels');
    expect(whereLine(g({ subjectCount: 1 }))).toBe('1 channel');
    expect(whereLine(g({ kinds: ['title'], subjectCount: 2 }))).toBe('2 titles');
    expect(whereLine(g({ kinds: ['title', 'channel'], subjectCount: 5 }))).toBe('5 titles and channels');
    expect(whereLine(g({ kinds: ['health'], subjectCount: 1 }))).toBe('1 check');
  });
  it('names the first few and counts the rest', () => {
    expect(namesLine(g({}))).toBe('Lucky Dog, Panico and 1 more');
    expect(namesLine(g({ subjectCount: 2 }))).toBe('Lucky Dog, Panico');
  });
  it('sums up the period, bugs first', () => {
    const bug = g({ class: 'bug', classLabel: 'Tachyon bug', count: 2 });
    expect(summaryLine({ bug: 2, source: 6 }, [bug, g({})], 7)).toBe('1 kind of Tachyon bug (2 times), 6 failures at the source in the last 7 days.');
    expect(summaryLine({ bug: 0, source: 1 }, [g({})], 1)).toBe('no Tachyon bugs, 1 failure at the source in the last day.');
    expect(summaryLine({ bug: 0, source: 0 }, [], 7)).toBe('No playback errors in the last 7 days.');
  });
});
