import { useState } from 'react';
import { fmtBytes } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAdminSources, useSettings, useSyncSources, useTestSource } from '../api';
import { SourceEditor } from '../SourceEditor';
import { SettingsForm } from './Settings';
import { fmtCount, fmtRelative, healthTone, pct } from '../format';
import { IRefresh } from '../icons';
import { useSortable, type SortValue } from '../sort';
import { Async, Card, DataTable, Dot, Empty, PageHeader, PercentBar, Pill, type Column } from '../ui';
import type { AdminSource, ProbeResult, SyncJob } from '../types';

const value = (s: AdminSource, key: string): SortValue => (key === 'connections' ? s.connections?.inUse : key === 'checked' ? Date.parse(s.checkedAt) : (s as unknown as Record<string, SortValue>)[key]);

function Jobs({ jobs }: { jobs: SyncJob[] }) {
  if (!jobs.length) return null;
  return (
    <Card title="Re-syncs">
      <ul className="ad-jobs">
        {jobs.slice(0, 8).map((j) => (
          <li key={j.id} className={`is-${j.state}`}>
            <div className="ad-job-top">
              <strong>{j.source}</strong>
              <Pill tone={j.state === 'done' ? 'ok' : j.state === 'failed' ? 'bad' : j.state === 'running' ? 'accent' : 'muted'}>{j.state === 'done' ? 'Finished' : j.state === 'failed' ? 'Failed' : j.state === 'running' ? 'Running' : 'Queued'}</Pill>
            </div>
            {j.state === 'running' && (
              <>
                <div className="ad-bar is-accent is-busy" role="progressbar" aria-label={`Re-sync of ${j.source}`}><i /></div>
                <span className="ad-job-line">{fmtCount(j.scanned)} files scanned{j.stats ? ` · ${fmtCount(j.stats.added ?? 0)} new, ${fmtCount(j.stats.changed ?? 0)} changed` : ''}</span>
              </>
            )}
            {j.state === 'done' && j.stats && <span className="ad-job-line">{fmtCount(j.scanned)} files scanned · {fmtCount(j.stats.added ?? 0)} new · {fmtCount(j.stats.changed ?? 0)} changed · {fmtCount(j.stats.removed ?? 0)} gone · {fmtRelative(j.finishedAt)}</span>}
            {j.state === 'failed' && <span className="ad-job-line ad-err">{j.error}</span>}
          </li>
        ))}
      </ul>
    </Card>
  );
}

export default function Sources() {
  usePageTitle('Sources');
  const q = useAdminSources();
  const test = useTestSource();
  const sync = useSyncSources();
  const [editing, setEditing] = useState<string | null>(null);
  const settings = useSettings();
  const [results, setResults] = useState<Record<string, ProbeResult>>({});
  const { sorted, sort, toggle } = useSortable(q.data?.sources, value);
  const running = (q.data?.jobs ?? []).filter((j) => j.state === 'running' || j.state === 'queued').map((j) => j.source);

  const runTest = (name: string) => test.mutate(name, { onSuccess: (r) => setResults((x) => ({ ...x, [name]: r })) });

  const columns: Column<AdminSource>[] = [
    {
      key: 'name',
      header: 'Source',
      sortable: true,
      cell: (s) => (
        <div className="ad-cell-stack">
          <strong>{s.name}</strong>
          <span className="ad-mono ad-clip" title={s.baseUrl ?? s.root ?? ''}>{s.baseUrl ?? s.root ?? s.kind}</span>
        </div>
      ),
    },
    { key: 'kind', header: 'Type', sortable: true, cell: (s) => <div className="ad-pills"><Pill>{s.kind === 'http' ? 'WebDAV / HTTP' : 'Local folder'}</Pill>{s.hasAuth && <Pill tone="muted" title="Credentials are saved on the server and never shown here">Signed in</Pill>}{s.restartPending && <Pill tone="warn" title="A saved connection limit applies after the next restart">Restart pending</Pill>}</div> },
    {
      key: 'health',
      header: 'Health',
      sortable: true,
      cell: (s) => {
        const r = results[s.name];
        return (
          <div className="ad-cell-stack">
            <span className="ad-health"><Dot tone={healthTone(s.health)} />{s.health === 'unknown' ? 'Not checked' : s.health[0].toUpperCase() + s.health.slice(1)}</span>
            <span>{s.latencyP50Ms != null ? `${s.latencyP50Ms} ms` : '—'} · {fmtRelative(s.checkedAt)}</span>
            {r && <span className={r.ok ? 'ad-ok' : 'ad-err'} role="status">Test: {r.ok ? `reachable in ${r.latencyMs} ms` : r.error ?? 'unreachable'}{r.status ? ` (${r.status})` : ''}</span>}
          </div>
        );
      },
    },
    {
      key: 'connections',
      header: 'Connections',
      sortable: true,
      cell: (s) =>
        s.connections ? (
          <div className="ad-conn">
            <PercentBar label={`${s.name} connections in use`} value={pct(s.connections.inUse, s.connections.max)} tone={s.connections.inUse >= s.connections.max ? 'warn' : 'accent'} />
            <span>{s.connections.inUse} of {s.connections.max}</span>
          </div>
        ) : (
          '—'
        ),
    },
    { key: 'files', header: 'Files', sortable: true, align: 'right', cell: (s) => fmtCount(s.files) },
    { key: 'bytes', header: 'Size', sortable: true, align: 'right', cell: (s) => fmtBytes(s.bytes, 1) },
    {
      key: 'actions',
      header: <span className="sr-only">Actions</span>,
      label: '',
      align: 'right',
      cell: (s) => (
        <div className="ad-row-actions">
          <button type="button" className="btn btn-sm focusable" onClick={() => setEditing(s.name)} aria-label={`Edit ${s.name}`}>Edit</button>
          <button type="button" className="btn btn-sm focusable" disabled={test.isPending && test.variables === s.name} onClick={() => runTest(s.name)} aria-label={`Test ${s.name}`}>{test.isPending && test.variables === s.name ? 'Testing…' : 'Test'}</button>
          <button type="button" className="btn btn-sm focusable" disabled={running.includes(s.name)} onClick={() => sync.mutate([s.name])} aria-label={`Re-sync ${s.name}`}><IRefresh size={16} />{running.includes(s.name) ? 'Syncing' : 'Re-sync'}</button>
        </div>
      ),
    },
  ];

  return (
    <>
      <PageHeader
        title="Sources"
        subtitle="Where the media lives. Edit a source to set its request budget and limits. Credentials are never shown here."
        actions={<button type="button" className="btn focusable" disabled={sync.isPending || running.length > 0} onClick={() => sync.mutate(null)}><IRefresh size={18} />Re-sync all</button>}
      />
      <Async q={q}>
        {(d) => (
          <>
            <Card pad={false}>
              <DataTable columns={columns} rows={sorted} rowKey={(s) => s.id} sort={sort} onSort={toggle} caption="Sources" empty={<Empty>No sources are registered. Add one in the setup wizard or in the server&apos;s config file.</Empty>} />
            </Card>
            <Jobs jobs={d.jobs} />
            <Async q={settings}>{(x) => <SettingsForm data={x} groups={['streaming']} title="Streaming defaults for every source" />}</Async>
            {editing && d.sources.find((x) => x.name === editing) && <SourceEditor source={d.sources.find((x) => x.name === editing)!} onClose={() => setEditing(null)} />}
          </>
        )}
      </Async>
    </>
  );
}
