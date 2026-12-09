import { describe, expect, it } from 'vitest';
import { failuresToday, fmtMs, fmtRate, fmtSpan, headline, sparkline } from './health';
import type { CanaryRunInfo, CanarySeriesPoint } from './types';

const NOW = new Date('2026-12-09T15:00:00').getTime();
const at = (hoursAgo: number) => new Date(NOW - hoursAgo * 3600_000).toISOString();
const run = (id: number, hoursAgo: number, failed: string[] = []): CanaryRunInfo => ({ id, at: at(hoursAgo), ok: failed.length === 0, durationMs: 9000, failed });
const probes = [{ id: 'movie_start', name: 'Movie start' }, { id: 'live_1', name: 'Live TV: HDHomeRun' }];

describe('formatting', () => {
  it('formats times, rates and spans', () => {
    expect(fmtMs(420)).toBe('420 ms');
    expect(fmtMs(2340)).toBe('2.3 s');
    expect(fmtMs(15_400)).toBe('15 s');
    expect(fmtMs(null)).toBe('–');
    expect(fmtRate(1)).toBe('100%');
    expect(fmtRate(0.985)).toBe('98.5%');
    expect(fmtRate(null)).toBe('–');
    expect(fmtSpan(20 * 60_000)).toBe('20 minutes');
    expect(fmtSpan(5 * 3600_000)).toBe('5 hours');
    expect(fmtSpan(3 * 86400_000)).toBe('3 days');
  });
});

describe('headline', () => {
  it('says nothing has run yet, or that checks are off', () => {
    expect(headline({ runs: [], probes: [], enabled: true }, NOW).text).toBe('No health check has run yet');
    expect(headline({ runs: [], probes: [], enabled: false }, NOW).text).toBe('Health checks are off');
  });
  it('counts failures today', () => {
    const runs = [run(1, 30, ['live_1']), run(2, 2, ['movie_start']), run(3, 1, ['movie_start']), run(4, 0.25)];
    expect(failuresToday(runs, probes, NOW)).toEqual([{ id: 'movie_start', name: 'Movie start', count: 2 }]);
    const h = headline({ runs, probes, enabled: true }, NOW);
    expect(h).toEqual({ tone: 'warn', text: 'Movie start failed 2 times today' });
  });
  it('is red while the latest run fails, and mentions other failing checks', () => {
    const runs = [run(1, 3, ['live_1']), run(2, 1, ['movie_start']), run(3, 0.25, ['movie_start'])];
    const h = headline({ runs, probes, enabled: true }, NOW);
    expect(h.tone).toBe('bad');
    expect(h.text).toBe('Movie start failed 2 times today, and 1 other check too');
  });
  it('says once for a single failure', () => {
    expect(headline({ runs: [run(1, 1, ['live_1']), run(2, 0.25)], probes, enabled: true }, NOW).text).toBe('Live TV: HDHomeRun failed once today');
  });
  it('is all good since the last failure, or since the first run', () => {
    const runs = [run(1, 80, ['movie_start']), run(2, 79), run(3, 1)];
    expect(headline({ runs, probes, enabled: true }, NOW)).toEqual({ tone: 'ok', text: 'All good for 3 days' });
    expect(headline({ runs: [run(1, 72), run(2, 1)], probes, enabled: true }, NOW).text).toBe('All good for 3 days');
    expect(headline({ runs: [run(1, 0.1), run(2, 0.05)], probes, enabled: true }, NOW).text).toBe('All good so far');
  });
});

describe('sparkline', () => {
  const pt = (ms: number | null, status: CanarySeriesPoint['status'] = 'ok'): CanarySeriesPoint => ({ at: '', ms, status });
  it('draws a line, breaks it at failures and marks them', () => {
    const s = sparkline([pt(1000), pt(2000), pt(null, 'fail'), pt(1500)], 100, 40, 6000);
    expect(s.path.match(/M/g)).toHaveLength(2);
    expect(s.fails).toHaveLength(1);
    expect(s.max).toBe(2000);
    expect(s.slowY).toBeNull();
  });
  it('shows the slow line when the data reaches it', () => {
    const s = sparkline([pt(1000), pt(9000, 'slow')], 100, 40, 6000);
    expect(s.max).toBe(9000);
    expect(s.slowY).not.toBeNull();
  });
});
