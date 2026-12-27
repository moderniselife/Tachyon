import { usePageTitle } from '../../lib/usePageTitle';
import { useRunTask, useTasks } from '../api';
import { fmtDateTime, fmtRelative, fmtSchedule } from '../format';
import { Async, Card, DataTable, Empty, PageHeader, Pill, useNow, type Column } from '../ui';
import { fmtSeconds } from '../../lib/format';
import type { TaskBacklog, TaskInfo, TaskLast24h, TaskPace } from '../types';

/** A wait in words: "about 2 days". */
export function fmtEta(secs: number): string {
  const h = secs / 3600;
  if (h < 1) return 'less than an hour';
  if (h < 48) return `about ${Math.round(h)} hour${Math.round(h) === 1 ? '' : 's'}`;
  const d = h / 24;
  if (d < 60) return `about ${Math.round(d)} days`;
  if (d < 730) return `about ${Math.round(d / 30)} months`;
  return 'more than 2 years';
}

const n = (v: number) => v.toLocaleString('en-US');

/** What is waiting and how long it takes: "2,300 episodes and 40 films waiting, about 2 days at the current pace". */
export function backlogLine(b: TaskBacklog): string {
  if (b.waiting === 0) return 'Nothing waiting';
  const what =
    b.episodes != null && b.films != null
      ? [b.episodes > 0 ? `${n(b.episodes)} episode${b.episodes === 1 ? '' : 's'}` : '', b.films > 0 ? `${n(b.films)} film${b.films === 1 ? '' : 's'}` : ''].filter(Boolean).join(' and ')
      : `${n(b.waiting)} file${b.waiting === 1 ? '' : 's'}`;
  const waiting = `${what} waiting`;
  return b.etaSecs == null ? `${waiting}, no estimate while it is not running` : `${waiting}, ${fmtEta(b.etaSecs)} at the current pace`;
}

/** The pace line under an analysis job: what it is doing, how fast, and what holds it back. */
export function paceLine(p: TaskPace): string {
  const rate = p.perHour != null && p.state !== 'off' ? ` · about ${n(Math.round(p.perHour))} an hour` : '';
  const cap = p.mode === 'ceiling' && p.ceilingPerHour != null ? ` (ceiling ${n(p.ceilingPerHour)} an hour)` : '';
  return `${p.message}${rate}${cap}`;
}

/** What a job got done in the last day, so a stall shows: "3 preview sets made in the last 24 hours, 17 jobs stopped to give way". */
export function last24hLine(id: string, l: TaskLast24h): string {
  const what = id === 'trickplay' ? ['preview set', 'preview sets'] : ['item', 'items'];
  const made = `${n(l.made)} ${l.made === 1 ? what[0] : what[1]} made`;
  const stopped = `${n(l.stopped)} job${l.stopped === 1 ? '' : 's'} stopped to give way`;
  return `${made} in the last 24 hours, ${stopped}`;
}

export default function Tasks() {
  usePageTitle('Scheduled tasks');
  const q = useTasks();
  const run = useRunTask();
  const now = useNow(5000);
  const columns: Column<TaskInfo>[] = [
    { key: 'name', header: 'Task', cell: (t) => <div className="ad-cell-stack"><strong>{t.name}</strong><span>{t.description}</span>{t.pace && <span className="ad-pace" data-limit={t.pace.limit ?? ''}>{paceLine(t.pace)}</span>}{t.last24h && <span className="ad-pace">{last24hLine(t.id, t.last24h)}</span>}{t.pace?.backlog && <span className="ad-pace" title={t.pace.backlog.countedAt ? `Counted ${fmtDateTime(t.pace.backlog.countedAt)}` : undefined}>{backlogLine(t.pace.backlog)}</span>}</div> },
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
