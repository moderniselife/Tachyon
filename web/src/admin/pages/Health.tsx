import { useState } from 'react';
import { usePageTitle } from '../../lib/usePageTitle';
import { useCanary, useRunCanary, useSettings } from '../api';
import { fmtDateTime, fmtRelative, healthTone } from '../format';
import { fmtMs, fmtRate, headline, sparkline, type HeadlineTone } from '../health';
import { Async, Card, DataTable, Dot, Empty, PageHeader, Pill, useNow, type Column } from '../ui';
import SearchBanner from '../SearchBanner';
import { SettingsForm } from './Settings';
import type { CanaryProbe, CanaryProbeSummary, CanarySourceStat, CanarySeriesPoint } from '../types';

const RANGES = [1, 7, 30];
const W = 168;
const H = 38;

function Trend({ series, slowMs, label }: { series: CanarySeriesPoint[]; slowMs: number; label: string }) {
  if (series.length < 2) return <span className="ad-muted">Not enough runs</span>;
  const s = sparkline(series, W, H, slowMs);
  return (
    <svg className="ad-spark" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={label}>
      {s.slowY != null && <line x1="0" x2={W} y1={s.slowY} y2={s.slowY} stroke="var(--tone-warn)" strokeOpacity="0.35" strokeDasharray="3 4" />}
      <path d={s.path} fill="none" stroke="var(--accent)" strokeWidth="1.6" strokeLinejoin="round" strokeLinecap="round" />
      {s.fails.map((f) => <circle key={f.x} cx={f.x} cy={f.y} r="2.6" fill="var(--tone-bad)" />)}
    </svg>
  );
}

function statusTone(s: string): 'ok' | 'warn' | 'bad' | 'muted' {
  return s === 'fail' ? 'bad' : s === 'slow' ? 'warn' : s === 'ok' ? 'ok' : 'muted';
}

const STATUS_WORD: Record<string, string> = { ok: 'Fine', slow: 'Slow', fail: 'Failed', skipped: 'Skipped' };

function Headline({ tone, text }: { tone: HeadlineTone; text: string }) {
  return (
    <p className={`ad-health-line is-${tone}`} role="status">
      <Dot tone={tone} />
      <span>{text}</span>
    </p>
  );
}

export default function Health() {
  usePageTitle('Health');
  const [days, setDays] = useState(7);
  const q = useCanary(days);
  const run = useRunCanary();
  const settings = useSettings();
  const now = useNow(30_000);
  const busy = run.isPending || !!q.data?.running;
  return (
    <>
      <PageHeader
        title="Health"
        subtitle="Real playback checks, so you hear about a problem before your viewers do."
        actions={
          <>
            <label className="ad-inline-select">
              <span className="sr-only">Show the last</span>
              <select value={days} onChange={(e) => setDays(Number(e.target.value))} className="focusable">
                {RANGES.map((d) => <option key={d} value={d}>{d === 1 ? 'Last day' : `Last ${d} days`}</option>)}
              </select>
            </label>
            <button type="button" className="btn btn-primary focusable" disabled={busy} onClick={() => run.mutate(undefined)}>{busy ? 'Checking…' : 'Run now'}</button>
          </>
        }
      />
      <SearchBanner always />
      <Async q={q} rows={6}>
        {(d) => {
          const h = headline(d, now);
          const latestById = new Map<string, CanaryProbe>((d.latest?.probes ?? []).map((p) => [p.id, p]));
          const columns: Column<CanaryProbeSummary>[] = [
            {
              key: 'probe',
              header: 'Check',
              cell: (p) => {
                const l = latestById.get(p.id);
                return (
                  <div className="ad-cell-stack">
                    <strong>{p.name}</strong>
                    <span>{l?.status === 'skipped' ? l.detail : l?.detail ?? ''}</span>
                  </div>
                );
              },
            },
            { key: 'now', header: 'Latest', cell: (p) => <Pill tone={statusTone(p.lastStatus)}>{STATUS_WORD[p.lastStatus]}{latestById.get(p.id)?.ms != null && p.lastStatus !== 'skipped' ? ` · ${fmtMs(latestById.get(p.id)?.ms)}` : ''}</Pill> },
            { key: 'trend', header: 'Time over the period', cell: (p) => <Trend series={p.series} slowMs={d.slowMs} label={`${p.name} time over the last ${d.days} ${d.days === 1 ? 'day' : 'days'}`} /> },
            { key: 'rate', header: 'Success', align: 'right', cell: (p) => <span title={`${p.runs} runs, ${p.slow} slow`}>{fmtRate(p.successRate)}</span> },
            { key: 'p95', header: 'p95', align: 'right', cell: (p) => fmtMs(p.p95Ms) },
            {
              key: 'fail',
              header: 'Last failure',
              cell: (p) =>
                p.lastFailure ? (
                  <div className="ad-cell-stack"><span title={fmtDateTime(p.lastFailure.at)}>{fmtRelative(p.lastFailure.at, now)}</span><span>{p.lastFailure.error}</span></div>
                ) : (
                  <span className="ad-muted">None</span>
                ),
            },
          ];
          const srcColumns: Column<CanarySourceStat>[] = [
            { key: 'name', header: 'Source', cell: (s) => <strong>{s.name}</strong> },
            { key: 'health', header: 'Health', cell: (s) => <Pill tone={healthTone(s.health)}>{s.health}</Pill> },
            { key: 'lat', header: 'Latency p50 / p95', align: 'right', cell: (s) => `${fmtMs(s.p50Ms)} / ${fmtMs(s.p95Ms)}` },
            { key: 'rpm', header: 'Requests a minute', align: 'right', cell: (s) => `${s.requestsLastMinute}${s.learnedRequestsPerMinute != null ? ` of ${s.learnedRequestsPerMinute} learned` : ''}` },
            { key: 'conn', header: 'Free connections', align: 'right', cell: (s) => `${s.freeConnections} of ${s.maxConnections}` },
            { key: 'busy', header: 'Provider', cell: (s) => (s.recentlyBusy ? <Pill tone="warn">Pushed back lately</Pill> : <span className="ad-muted">Fine</span>) },
          ];
          const host = d.latest?.host;
          return (
            <div className="ad-stack">
              <Card>
                <Headline {...h} />
                <p className="ad-hint">
                  {d.latest ? `Last check ${fmtRelative(d.latest.at, now)}, took ${fmtMs(d.latest.durationMs)}. ` : ''}
                  {d.enabled ? `Runs every ${d.intervalMinutes} ${d.intervalMinutes === 1 ? 'minute' : 'minutes'}. A start over ${d.failMs / 1000} seconds fails; over ${d.slowMs / 1000} seconds is slow.` : 'Health checks are switched off below.'}
                </p>
              </Card>
              <Card title="Checks" pad={false}>
                <DataTable columns={columns} rows={d.probes} rowKey={(p) => p.id} caption="Health checks" empty={<Empty>Nothing has been checked yet. Press Run now to try it.</Empty>} />
              </Card>
              {d.latest && d.latest.sources.length > 0 && (
                <Card title="Sources at the last check" pad={false}>
                  <DataTable columns={srcColumns} rows={d.latest.sources} rowKey={(s) => s.name} caption="Sources at the last health check" />
                </Card>
              )}
              {host && (
                <Card title="This server">
                  <p className="ad-hint">
                    Disk pressure (1 minute average): {host.ioPressureAvg60 == null ? 'not available' : `${host.ioPressureAvg60}%`} · Free disk space: {host.diskFreePercent == null ? 'not available' : `${host.diskFreePercent}%`}
                  </p>
                </Card>
              )}
              {settings.data && <SettingsForm data={settings.data} groups={['health']} title="Health checks" />}
            </div>
          );
        }}
      </Async>
    </>
  );
}
