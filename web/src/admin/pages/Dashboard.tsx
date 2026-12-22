import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { fmtBytes } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useDashboard, useRunCanary, useSyncSources } from '../api';
import { SERIES, Sparkline, Stacked } from '../charts';
import { fmtCount, fmtPercent, fmtRelative, fmtUptime, healthTone, methodLabel, methodTone, pct, type Tone } from '../format';
import { Async, Card, Dot, Empty, Meter, PageHeader, Pill, Stat, TableWrap } from '../ui';
import type { Dashboard as DashboardData } from '../types';
import { ProgressLine, SessionTitle } from './NowPlaying';
import NeedsYou from '../NeedsYou';

const HISTORY = 40;

/** Keeps the last readings of CPU and memory so the dashboard can draw them live. */
function useTrend(d: DashboardData | undefined) {
  const [cpu, setCpu] = useState<number[]>([]);
  const [mem, setMem] = useState<number[]>([]);
  const seen = useRef<DashboardData | undefined>(undefined);
  const cpuNow = d?.system.cpuPercent ?? null;
  const memNow = d?.system.memTotal ? pct(d.system.memUsed, d.system.memTotal) : null;
  useEffect(() => {
    if (!d || seen.current === d) return;
    seen.current = d;
    if (cpuNow != null) setCpu((a) => [...a, cpuNow].slice(-HISTORY));
    if (memNow != null) setMem((a) => [...a, memNow].slice(-HISTORY));
  }, [d, cpuNow, memNow]);
  return { cpu, mem };
}

function System({ d }: { d: DashboardData }) {
  const s = d.system;
  const { cpu, mem } = useTrend(d);
  const memPct = s.memTotal ? pct(s.memUsed, s.memTotal) : 0;
  const diskUsed = s.disk ? s.disk.total - s.disk.free : 0;
  return (
    <Card title="System" className="ad-span-2">
      <div className="ad-system">
        <div>
          <Meter label="CPU" text={`${fmtPercent(s.cpuPercent)} of ${s.cpus} ${s.cpus === 1 ? 'core' : 'cores'}`} value={s.cpuPercent ?? 0} />
          {cpu.length > 1 && <Sparkline values={cpu} ariaLabel={`CPU use over the last ${cpu.length} readings`} />}
        </div>
        <div>
          <Meter label="Memory" text={s.memTotal ? `${fmtBytes(s.memUsed ?? 0, 1)} of ${fmtBytes(s.memTotal, 1)}` : '—'} value={memPct} />
          {mem.length > 1 && <Sparkline values={mem} ariaLabel={`Memory use over the last ${mem.length} readings`} color="#5EEAD4" />}
        </div>
      </div>
      <dl className="ad-kv">
        {s.disk && (
          <div>
            <dt>Cache disk</dt>
            <dd>
              <Meter label="Used" text={`${fmtBytes(s.disk.free, 1)} free of ${fmtBytes(s.disk.total, 1)}`} value={pct(diskUsed, s.disk.total)} />
              <div className="ad-path" title={s.disk.path}>{s.disk.path}</div>
            </dd>
          </div>
        )}
        <div><dt>Open indexes</dt><dd>{fmtCount(d.cache.entries)} · {fmtBytes(d.cache.bytes, 1)}</dd></div>
        <div><dt>Server process</dt><dd>{s.processRss != null ? `${fmtBytes(s.processRss, 0)} memory` : '—'}</dd></div>
        <div><dt>Load average</dt><dd>{s.load ? s.load.map((n) => n.toFixed(2)).join(' · ') : '—'}</dd></div>
      </dl>
    </Card>
  );
}

function Indexer({ d }: { d: DashboardData }) {
  const ix = d.indexer;
  if (!ix) return <Card title="Indexer"><Empty>The indexer is not running on this server.</Empty></Card>;
  const order = ['Now', 'NextUp', 'New', 'Background'];
  const names: Record<string, string> = { Now: 'Playing now', NextUp: 'Next up', New: 'New arrivals', Background: 'Back catalogue' };
  const rows = order.map((k) => [k, ix.queuedByPriority[k] ?? 0] as const);
  return (
    <Card title="Indexer" actions={<Link to="/admin/tasks" className="ad-link focusable">Tasks</Link>}>
      <div className="ad-stats ad-stats-2">
        <Stat label="Queued" value={fmtCount(ix.queued)} />
        <Stat label="Running" value={fmtCount(ix.running)} tone={ix.running ? 'accent' : undefined} />
        <Stat label="Built" value={fmtCount(ix.built)} hint={`${ix.perMinute.toFixed(1)} per minute`} />
        <Stat label="Failed" value={fmtCount(ix.failed)} tone={ix.failed ? 'bad' : undefined} />
      </div>
      <ul className="ad-lines">
        {rows.map(([k, n]) => <li key={k}><span>{names[k]}</span><strong>{fmtCount(n)}</strong></li>)}
        {!!ix.waiting && (
          <li><span>Waiting for {ix.sourcesDown?.length ? ix.sourcesDown.join(', ') : 'a source'} to come back</span><strong>{fmtCount(ix.waiting)}</strong></li>
        )}
      </ul>
    </Card>
  );
}

function Libraries({ d }: { d: DashboardData }) {
  const parts = d.libraries.map((l, i) => ({ key: l.id, label: l.name, value: l.bytes, color: SERIES[i % SERIES.length] }));
  if (d.unassigned.files > 0) parts.push({ key: 'none', label: 'Unassigned', value: d.unassigned.bytes, color: '#475069' });
  return (
    <Card title="Libraries" className="ad-span-2" actions={<Link to="/admin/libraries" className="ad-link focusable">Manage</Link>}>
      {d.libraries.length === 0 ? (
        <Empty action={<Link to="/admin/libraries" className="btn btn-sm focusable">Add a library</Link>}>No libraries yet.</Empty>
      ) : (
        <>
          <Stacked parts={parts} format={(n) => fmtBytes(n, 1)} />
          <TableWrap>
            <table className="ad-table ad-table-tight">
              <caption className="sr-only">Titles and files per library</caption>
              <thead><tr><th scope="col">Library</th><th scope="col" className="is-r">Titles</th><th scope="col" className="is-r">Files</th><th scope="col" className="is-r">Size</th></tr></thead>
              <tbody>
                {d.libraries.map((l) => (
                  <tr key={l.id}><td>{l.name}</td><td className="is-r">{fmtCount(l.titles)}</td><td className="is-r">{fmtCount(l.files)}</td><td className="is-r">{fmtBytes(l.bytes, 1)}</td></tr>
                ))}
                <tr className="ad-total"><td>Total</td><td className="is-r">{fmtCount(d.totals.titles)}</td><td className="is-r">{fmtCount(d.totals.files)}</td><td className="is-r">{fmtBytes(d.totals.bytes, 1)}</td></tr>
              </tbody>
            </table>
          </TableWrap>
        </>
      )}
    </Card>
  );
}

function Sources({ d }: { d: DashboardData }) {
  return (
    <Card title="Source health" actions={<Link to="/admin/sources" className="ad-link focusable">Sources</Link>}>
      {d.sources.length === 0 ? (
        <Empty>No sources are registered.</Empty>
      ) : (
        <ul className="ad-sources">
          {d.sources.map((s) => (
            <li key={s.id}>
              <Dot tone={healthTone(s.health)} />
              <div className="ad-src-main">
                <strong>{s.name}</strong>
                <span>{s.health === 'unknown' ? 'not checked yet' : s.health}{s.latencyP50Ms != null ? ` · ${s.latencyP50Ms} ms` : ''}</span>
              </div>
              {s.connections && <span className="ad-src-conn" title="Connections in use">{s.connections.inUse}/{s.connections.max}</span>}
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

function NowPlayingCard({ d }: { d: DashboardData }) {
  return (
    <Card title="Now playing" className="ad-span-2" actions={<Link to="/admin/now-playing" className="ad-link focusable">Details</Link>}>
      {d.nowPlaying.length === 0 ? (
        <Empty>Nobody is watching right now.</Empty>
      ) : (
        <ul className="ad-np-mini">
          {d.nowPlaying.map((s) => (
            <li key={s.id}>
              <div className="ad-np-mini-top">
                <SessionTitle s={s} />
                <Pill tone={methodTone(s.method)}>{methodLabel(s.method)}</Pill>
              </div>
              <span className="ad-np-who">{s.user}{s.profile && s.profile !== s.user ? ` (${s.profile})` : ''} · {s.client}</span>
              <ProgressLine s={s} />
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

function RecentPlays({ d }: { d: DashboardData }) {
  return (
    <>
      <Card title="Recent plays" className="ad-span-2" actions={<Link to="/admin/activity" className="ad-link focusable">Activity</Link>}>
        {d.recentPlays.length === 0 ? (
          <Empty>No plays recorded yet.</Empty>
        ) : (
          <ul className="ad-feed">
            {d.recentPlays.map((h) => (
              <li key={h.id}>
                <div><strong>{h.title}</strong><span>{h.user} · {h.client}</span></div>
                <time dateTime={h.startedAt}>{fmtRelative(h.startedAt)}</time>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </>
  );
}

function RecentlyAdded({ d }: { d: DashboardData }) {
  return (
    <>
      <Card title="Recently added">
        {d.recentAdditions.length === 0 ? (
          <Empty>Nothing has been added yet.</Empty>
        ) : (
          <ul className="ad-feed">
            {d.recentAdditions.map((a) => (
              <li key={a.id}>
                <div><strong>{a.title}{a.year ? ` (${a.year})` : ''}</strong><span>{a.library ?? 'Unassigned'}</span></div>
                <time dateTime={a.addedAt}>{fmtRelative(a.addedAt)}</time>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </>
  );
}

export default function Dashboard() {
  usePageTitle('Admin dashboard');
  const q = useDashboard();
  const sync = useSyncSources();
  const check = useRunCanary();
  return (
    <>
      <PageHeader title="Dashboard" subtitle={q.data ? `${q.data.server.name} · version ${q.data.server.version} · up ${fmtUptime(q.data.server.uptimeSecs)}` : 'Live view of this server, refreshed every 5 seconds.'}
        actions={
          <>
            <button type="button" className="btn focusable" disabled={sync.isPending} onClick={() => sync.mutate(null)}>Sync sources</button>
            <button type="button" className="btn focusable" disabled={check.isPending} onClick={() => check.mutate()}>{check.isPending ? 'Checking…' : 'Check health'}</button>
          </>
        }
      />
      <Async q={q} rows={6}>
        {(d) => {
          const sourceTone: Tone = d.sources.some((s) => s.health === 'down') ? 'bad' : d.sources.some((s) => s.health === 'degraded') ? 'warn' : 'ok';
          const up = d.sources.filter((s) => s.health === 'healthy').length;
          return (
            // Two independent columns, not a grid of rows: a short card never leaves a hole beside a tall one.
            <div className="ad-dash">
              <div className="ad-stats">
                <Stat label="Now playing" value={d.nowPlaying.length} hint={d.nowPlaying.length ? `${d.nowPlaying.filter((s) => s.method !== 'direct').length} transcoding or remuxing` : 'idle'} tone={d.nowPlaying.length ? 'accent' : undefined} />
                <Stat label="Titles" value={fmtCount(d.totals.titles)} hint={`${fmtCount(d.totals.files)} files`} />
                <Stat label="Library size" value={fmtBytes(d.totals.bytes, 1)} hint={`${d.libraries.length} ${d.libraries.length === 1 ? 'library' : 'libraries'}`} />
                <Stat label="Sources" value={`${up} of ${d.sources.length}`} hint="healthy" tone={d.sources.length ? sourceTone : undefined} />
              </div>
              <NeedsYou d={d} />
              <div className="ad-dash-cols">
                <div className="ad-dash-col">
                  <NowPlayingCard d={d} />
                  <System d={d} />
                  <Libraries d={d} />
                  <RecentPlays d={d} />
                </div>
                <div className="ad-dash-col">
                  <Sources d={d} />
                  <Indexer d={d} />
                  <RecentlyAdded d={d} />
                </div>
              </div>
            </div>
          );
        }}
      </Async>
    </>
  );
}
