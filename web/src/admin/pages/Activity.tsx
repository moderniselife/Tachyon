import { useCallback, useState } from 'react';
import { usePageTitle } from '../../lib/usePageTitle';
import { useHistory, useStats, useStreamStops } from '../api';
import { BarChart, Donut, HBars, SERIES } from '../charts';
import { fmtCount, fmtDay, fmtDateTime, fmtRelative, fmtWatch, methodLabel, methodTone } from '../format';
import { useSortable, type SortValue } from '../sort';
import { Async, Card, DataTable, Empty, Field, PageHeader, Pill, Stat, useDebounced, type Column } from '../ui';
import type { ActivityStats, HistoryItem, Method, StreamStop } from '../types';
import { STOP_DEFAULT } from './NowPlaying';

const RANGES = [7, 30, 90] as const;
const METHOD_COLOR: Record<Method, string> = { direct: '#5EEAD4', remux: '#7C9CFF', transcode: '#F0B35A' };

type UserRow = ActivityStats['perUser'][number];
const userValue = (r: UserRow, key: string): SortValue => (key === 'last' ? r.lastPlayed && Date.parse(r.lastPlayed) : (r as unknown as Record<string, SortValue>)[key]);

function Users({ rows }: { rows: UserRow[] }) {
  const { sorted, sort, toggle } = useSortable(rows, userValue, { key: 'plays', dir: 'desc' });
  const columns: Column<UserRow>[] = [
    { key: 'user', header: 'User', sortable: true, cell: (r) => <strong>{r.user}</strong> },
    { key: 'plays', header: 'Plays', sortable: true, align: 'right', cell: (r) => fmtCount(r.plays) },
    { key: 'minutes', header: 'Watch time', sortable: true, align: 'right', cell: (r) => fmtWatch(r.minutes) },
    { key: 'last', header: 'Last played', sortable: true, align: 'right', cell: (r) => fmtRelative(r.lastPlayed) },
  ];
  return <DataTable columns={columns} rows={sorted} rowKey={(r) => r.user} sort={sort} onSort={toggle} caption="Plays per user" empty={<Empty>No plays in this period.</Empty>} />;
}

function History() {
  const [text, setText] = useState('');
  const [user, setUser] = useState('');
  const q = useDebounced(text);
  const u = useDebounced(user);
  const hq = useHistory(q.trim(), u.trim());
  const items = hq.data?.pages.flatMap((p) => p.items) ?? [];
  const value = useCallback((r: HistoryItem, key: string): SortValue => (key === 'started' ? Date.parse(r.startedAt) : key === 'watched' ? r.watchedSecs : (r as unknown as Record<string, SortValue>)[key]), []);
  const { sorted, sort, toggle } = useSortable(items, value, { key: 'started', dir: 'desc' });
  const columns: Column<HistoryItem>[] = [
    { key: 'started', header: 'When', sortable: true, cell: (r) => <span title={fmtDateTime(r.startedAt)}>{fmtRelative(r.startedAt)}</span> },
    { key: 'user', header: 'User', sortable: true, cell: (r) => r.user },
    { key: 'title', header: 'Title', sortable: true, cell: (r) => <span className="ad-clip" title={r.title}>{r.title}</span> },
    { key: 'client', header: 'Client', sortable: true, cell: (r) => <div className="ad-cell-stack"><span>{r.client || 'Unknown'}</span><span>{r.ip ?? ''}</span></div> },
    { key: 'method', header: 'Method', sortable: true, cell: (r) => <Pill tone={methodTone(r.method)}>{methodLabel(r.method)}</Pill> },
    { key: 'watched', header: 'Watched', sortable: true, align: 'right', cell: (r) => (r.watchedSecs != null ? fmtWatch(r.watchedSecs / 60) : '—') },
  ];
  return (
    <Card title="History" pad={false}>
      <div className="ad-toolbar">
        <Field label="Search"><input className="field ad-input" type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder="Title, user or client" /></Field>
        <Field label="User"><input className="field ad-input" value={user} onChange={(e) => setUser(e.target.value)} placeholder="Exact name" /></Field>
      </div>
      <Async q={hq}>
        {() => (
          <>
            <DataTable columns={columns} rows={sorted} rowKey={(r) => r.id} sort={sort} onSort={toggle} caption="Play history" empty={<Empty>No plays match.</Empty>} />
            {hq.hasNextPage && (
              <div className="ad-more"><button type="button" className="btn btn-sm focusable" disabled={hq.isFetchingNextPage} onClick={() => void hq.fetchNextPage()}>{hq.isFetchingNextPage ? 'Loading…' : 'Load more'}</button></div>
            )}
          </>
        )}
      </Async>
    </Card>
  );
}

/** Streams an admin ended from Now Playing: who stopped what, and what the viewer was told. */
function Stops() {
  const q = useStreamStops();
  const columns: Column<StreamStop>[] = [
    { key: 'when', header: 'When', cell: (r) => <span title={fmtDateTime(r.stoppedAt)}>{fmtRelative(r.stoppedAt)}</span> },
    { key: 'admin', header: 'Stopped by', cell: (r) => <>{r.admin}{r.all && <> <Pill tone="muted">Stop all</Pill></>}</> },
    { key: 'stream', header: 'Stream', cell: (r) => <div className="ad-cell-stack"><span className="ad-clip" title={r.title}>{r.title}</span><span>{r.user || 'Unknown viewer'}{r.client ? ` · ${r.client}` : ''}</span></div> },
    { key: 'message', header: 'Message shown', cell: (r) => (r.message ? r.message : <span className="ad-muted">{STOP_DEFAULT}</span>) },
  ];
  return (
    <Card title="Stopped streams" pad={false}>
      <Async q={q}>
        {(rows) => <DataTable columns={columns} rows={rows} rowKey={(r) => r.id} caption="Streams stopped by an admin" empty={<Empty>No stream has been stopped from Now Playing.</Empty>} />}
      </Async>
    </Card>
  );
}

export default function Activity() {
  usePageTitle('Activity');
  const [days, setDays] = useState<number>(30);
  const q = useStats(days);
  return (
    <>
      <PageHeader
        title="Activity"
        subtitle="Who watched what, and how it was delivered."
        actions={
          <div className="chips" role="radiogroup" aria-label="Period">
            {RANGES.map((r) => <button key={r} type="button" role="radio" aria-checked={days === r} className={`chip focusable ${days === r ? 'is-on' : ''}`} onClick={() => setDays(r)}>{r} days</button>)}
          </div>
        }
      />
      <div className="ad-grid">
        <Async q={q} rows={5}>
          {(s) => (
            <>
              <div className="ad-stats ad-span-3">
                <Stat label="Plays" value={fmtCount(s.totals.plays)} hint={`last ${s.days} days`} />
                <Stat label="Watch time" value={fmtWatch(s.totals.minutes)} />
                <Stat label="Active users" value={fmtCount(s.totals.users)} />
                <Stat label="Busiest day" value={(() => { const b = [...s.perDay].sort((a, c) => c.plays - a.plays)[0]; return b && b.plays ? fmtDay(b.day) : '—'; })()} hint={(() => { const b = [...s.perDay].sort((a, c) => c.plays - a.plays)[0]; return b && b.plays ? `${b.plays} plays` : 'no plays yet'; })()} />
              </div>
              <Card title="Plays per day" className="ad-span-3">
                <BarChart
                  ariaLabel={`Plays per day over the last ${s.days} days: ${s.totals.plays} in total`}
                  data={s.perDay.map((d) => ({ key: d.day, label: fmtDay(d.day), value: d.plays, title: `${fmtDay(d.day, 'long')}: ${d.plays} ${d.plays === 1 ? 'play' : 'plays'}, ${fmtWatch(d.minutes)}` }))}
                />
              </Card>
              <div className="ad-dash-cols ad-span-3">
              <div className="ad-dash-col">
              <Card title="Top titles">
                {s.topTitles.length ? <HBars items={s.topTitles.map((t) => ({ key: t.title, label: t.title, value: t.plays, sub: `${t.users} ${t.users === 1 ? 'viewer' : 'viewers'}` }))} format={(n) => `${n} ${n === 1 ? 'play' : 'plays'}`} /> : <Empty>No plays in this period.</Empty>}
              </Card>
              <Card title="Per user" pad={false}><Users rows={s.perUser} /></Card>
              </div>
              <div className="ad-dash-col">
              <Card title="Delivery">
                {s.byMethod.length ? (
                  <Donut ariaLabel="Plays by delivery method" slices={s.byMethod.map((m) => ({ key: m.method, label: methodLabel(m.method), value: m.plays, color: METHOD_COLOR[m.method] ?? '#94A3B8' }))} centre={<><strong>{fmtCount(s.totals.plays)}</strong><span>plays</span></>} />
                ) : (
                  <Empty>No plays in this period.</Empty>
                )}
              </Card>
              <Card title="Clients">
                {s.byClient.length ? <HBars color={SERIES[1]} items={s.byClient.map((c) => ({ key: c.client, label: c.client, value: c.plays }))} /> : <Empty>No plays in this period.</Empty>}
              </Card>
              </div>
              </div>
            </>
          )}
        </Async>
        <div className="ad-span-3"><Stops /></div>
        <div className="ad-span-3"><History /></div>
      </div>
    </>
  );
}
