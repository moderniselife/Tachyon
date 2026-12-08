import { describe, expect, it } from 'vitest';
import { appendLogs, levelAtLeast, lineMatches, logsToText } from './logs';
import type { LogLine } from './types';

const line = (seq: number, level: LogLine['level'] = 'INFO', message = `m${seq}`, target = 'app'): LogLine => ({ seq, time: '2026-01-01T00:00:00Z', level, target, message });

describe('log viewer helpers', () => {
  it('appends only unseen lines in order', () => {
    const base = [line(1), line(2)];
    expect(appendLogs(base, [line(2), line(4), line(3)]).map((l) => l.seq)).toEqual([1, 2, 3, 4]);
    expect(appendLogs(base, [line(1)])).toBe(base);
  });
  it('keeps only the newest lines past the cap', () => {
    const out = appendLogs([line(1), line(2), line(3)], [line(4), line(5)], 4);
    expect(out.map((l) => l.seq)).toEqual([2, 3, 4, 5]);
  });
  it('filters by level and text like the server', () => {
    expect(levelAtLeast('WARN', 'INFO')).toBe(true);
    expect(levelAtLeast('DEBUG', 'INFO')).toBe(false);
    expect(levelAtLeast('TRACE', 'all')).toBe(true);
    expect(lineMatches(line(1, 'INFO', 'Probe Failed', 'indexer'), 'all', 'probe')).toBe(true);
    expect(lineMatches(line(1, 'INFO', 'x', 'Indexer'), 'all', 'INDEX')).toBe(true);
    expect(lineMatches(line(1, 'INFO', 'x'), 'ERROR', '')).toBe(false);
  });
  it('exports lines as text', () => {
    expect(logsToText([line(1, 'WARN', 'hello', 'a')])).toBe('2026-01-01T00:00:00Z WARN  a: hello');
  });
});
