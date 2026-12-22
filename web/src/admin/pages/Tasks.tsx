import { usePageTitle } from '../../lib/usePageTitle';
import { useRunTask, useTasks } from '../api';
import { fmtDateTime, fmtRelative, fmtSchedule } from '../format';
import { Async, Card, DataTable, Empty, PageHeader, Pill, useNow, type Column } from '../ui';
import { fmtSeconds } from '../../lib/format';
import type { TaskInfo, TaskPace } from '../types';

/** The pace line under an analysis job: what it is doing, how fast, and what holds it back. */
export function paceLine(p: TaskPace): string {
  const rate = p.perHour != null && p.state !== 'off' ? ` · about ${Math.round(p.perHour).toLocaleString()} an hour` : '';
  const cap = p.mode === 'ceiling' && p.ceilingPerHour != null ? ` (ceiling ${p.ceilingPerHour.toLocaleString()} an hour)` : '';
  return `${p.message}${rate}${cap}`;
}

export default function Tasks() {
  usePageTitle('Scheduled tasks');
  const q = useTasks();
  const run = useRunTask();
  const now = useNow(5000);
  const columns: Column<TaskInfo>[] = [
    { key: 'name', header: 'Task', cell: (t) => <div className="ad-cell-stack"><strong>{t.name}</strong><span>{t.description}</span>{t.pace && <span className="ad-pace" data-limit={t.pace.limit ?? ''}>{paceLine(t.pace)}</span>}</div> },
    { key: 'schedule', header: 'Schedule', cell: (t) => fmtSchedule(t.schedule, t.intervalSecs) },
    {
      key: 'last',
      header: 'Last run',
      cell: (t) =>
        t.lastRun ? (
          <div className="ad-cell-stack"><span title={fmtDateTime(t.lastRun)}>{fmtRelative(t.lastRun, now)}{t.lastDurationMs != null ? ` · took ${fmtSeconds(t.lastDurationMs, 1)}` : ''}</span><span>{t.lastResult}</span></div>
        ) : t.lastResult ? (
          <span>{t.lastResult}</span>
        ) : (
          <span className="ad-muted">Not run yet</span>
        ),
    },
    { key: 'next', header: 'Next run', cell: (t) => (t.nextRun ? <span title={fmtDateTime(t.nextRun)}>{fmtRelative(t.nextRun, now)}</span> : <span className="ad-muted">{t.schedule === 'continuous' ? '—' : 'Not scheduled'}</span>) },
    { key: 'state', header: 'Status', cell: (t) => <Pill tone={t.state === 'running' ? 'accent' : t.state === 'disabled' ? 'warn' : 'muted'}>{t.state === 'running' ? 'Running' : t.state === 'disabled' ? 'Off' : 'Idle'}</Pill> },
    {
      key: 'run',
      header: <span className="sr-only">Actions</span>,
      label: '',
      align: 'right',
      cell: (t) =>
        t.runnable ? (
          <button type="button" className="btn btn-sm focusable" disabled={t.state === 'running' || (run.isPending && run.variables === t.id)} onClick={() => run.mutate(t.id)} aria-label={`Run ${t.name} now`}>Run now</button>
        ) : (
          <span className="ad-muted">—</span>
        ),
    },
  ];
  return (
    <>
      <PageHeader title="Scheduled Tasks" subtitle="Background work this server does on its own." />
      <Async q={q}>
        {(tasks) => (
          <Card pad={false}>
            <DataTable columns={columns} rows={tasks} rowKey={(t) => t.id} caption="Scheduled tasks" empty={<Empty>No background tasks are registered.</Empty>} />
          </Card>
        )}
      </Async>
    </>
  );
}
