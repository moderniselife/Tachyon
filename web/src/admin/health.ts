// Pure logic of the Health page: the headline, failure counts and the sparkline geometry.
import type { CanaryProbeSummary, CanaryResponse, CanaryRunInfo, CanarySeriesPoint } from './types';

export type HeadlineTone = 'ok' | 'warn' | 'bad' | 'muted';

/** "420 ms" or "2.3 s". */
export function fmtMs(ms: number | null | undefined): string {
  if (ms == null) return '–';
  return ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)} s`;
}

/** "100%", "98.5%"; "–" when the probe never ran. */
export function fmtRate(rate: number | null | undefined): string {
  if (rate == null) return '–';
  const p = rate * 100;
  return `${Number.isInteger(p) ? p : p.toFixed(1)}%`;
}

/** "3 days", "5 hours", "20 minutes". */
export function fmtSpan(ms: number): string {
  const min = Math.floor(ms / 60_000);
  if (min < 60) return `${Math.max(1, min)} ${min <= 1 ? 'minute' : 'minutes'}`;
  const h = Math.floor(min / 60);
  if (h < 48) return `${h} ${h === 1 ? 'hour' : 'hours'}`;
  const d = Math.floor(h / 24);
  return `${d} days`;
}

function localMidnight(now: number): number {
  const d = new Date(now);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

export interface TodayFailure {
  id: string;
  name: string;
  count: number;
}

/** Failures since local midnight, most frequent first. */
export function failuresToday(runs: CanaryRunInfo[], probes: Pick<CanaryProbeSummary, 'id' | 'name'>[], now: number): TodayFailure[] {
  const since = localMidnight(now);
  const counts = new Map<string, number>();
  for (const r of runs) {
    if (new Date(r.at).getTime() < since) continue;
    for (const id of r.failed) counts.set(id, (counts.get(id) ?? 0) + 1);
  }
  const name = (id: string) => probes.find((p) => p.id === id)?.name ?? id;
  return [...counts].map(([id, count]) => ({ id, name: name(id), count })).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
}

export interface Headline {
  tone: HeadlineTone;
  text: string;
}

/** The status line at the top: "All good for 3 days" or "Movie start failed 2 times today". */
export function headline(d: Pick<CanaryResponse, 'runs' | 'enabled'> & { probes: Pick<CanaryProbeSummary, 'id' | 'name'>[] }, now: number): Headline {
  if (!d.runs.length) return { tone: 'muted', text: d.enabled ? 'No health check has run yet' : 'Health checks are off' };
  const latest = d.runs[d.runs.length - 1];
  const today = failuresToday(d.runs, d.probes, now);
  if (today.length) {
    const [top, ...rest] = today;
    const times = top.count === 1 ? 'once' : `${top.count} times`;
    const more = rest.length ? `, and ${rest.length} other ${rest.length === 1 ? 'check' : 'checks'} too` : '';
    return { tone: latest.ok ? 'warn' : 'bad', text: `${top.name} failed ${times} today${more}` };
  }
  if (!latest.ok) return { tone: 'bad', text: 'The latest check failed' };
  // No failure today: how long since the last one in range (or since the first run, if none).
  const lastFail = [...d.runs].reverse().find((r) => !r.ok);
  const from = new Date((lastFail ?? d.runs[0]).at).getTime();
  const span = now - from;
  if (span < 30 * 60_000) return { tone: 'ok', text: d.runs.length > 1 ? 'All good so far' : 'All good on the first check' };
  return { tone: 'ok', text: `All good for ${fmtSpan(span)}` };
}

export interface Spark {
  /** SVG path of the latency line; segments break at missing values. */
  path: string;
  /** Failed runs, drawn as dots along the top. */
  fails: { x: number; y: number }[];
  /** The axis maximum in ms. */
  max: number;
  /** Where the "slow" threshold falls, 0 at the top; null when above the chart. */
  slowY: number | null;
}

/** Sparkline geometry for a probe's series in a `w` x `h` box. */
export function sparkline(series: CanarySeriesPoint[], w: number, h: number, slowMs: number): Spark {
  const pad = 4;
  const ms = series.map((p) => p.ms ?? 0);
  const max = Math.max(1000, ...ms);
  const x = (i: number) => (series.length < 2 ? w / 2 : pad + (i / (series.length - 1)) * (w - pad * 2));
  const y = (v: number) => h - pad - (Math.min(v, max) / max) * (h - pad * 2);
  let path = '';
  let pen = false;
  const fails: Spark['fails'] = [];
  series.forEach((p, i) => {
    if (p.status === 'fail') fails.push({ x: x(i), y: pad + 2 });
    if (p.ms == null || p.status === 'fail') {
      pen = false;
      return;
    }
    path += `${pen ? 'L' : 'M'}${x(i).toFixed(1)} ${y(p.ms).toFixed(1)}`;
    pen = true;
  });
  return { path, fails, max, slowY: slowMs <= max ? y(slowMs) : null };
}

/** The probes that failed in a run. */
export function failedProbes(run: { probes: { status: string; name: string }[] }): { name: string }[] {
  return run.probes.filter((p) => p.status === 'fail');
}
