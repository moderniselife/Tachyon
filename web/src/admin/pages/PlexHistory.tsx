import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAct } from '../api';
import { Async, Card, DataTable, Empty, Field, PageHeader, Pill } from '../ui';

interface Applied {
  watched?: number;
  inProgress?: number;
  notInLibrary?: number;
  pending?: number;
  error?: string;
}

interface Account {
  id: number;
  name: string;
  watched: number;
  inProgress: number;
  profile: { id: number; name: string; user: string; linkedToPlex: boolean } | null;
  appliedAt?: string | null;
  applied?: Applied | null;
}

interface Status {
  import?: { path: string; running: boolean; error?: string; result?: { accounts: number; plays: number; skipped: number }; finishedAt?: string } | null;
  accounts: Account[];
  profiles: { id: number; name: string; user: string; plexUsername?: string | null }[];
}

const KEY = ['admin', 'plex-history'];
const SUGGESTED = '/home/joseph/tachyon/plex-history/com.plexapp.plugins.library.db';

function state(a: Account) {
  if (!a.profile) return <Pill>Not assigned</Pill>;
  if (a.applied?.error) return <Pill tone="bad">{a.applied.error}</Pill>;
  if (a.appliedAt) return <Pill tone="ok">Brought in{a.applied?.notInLibrary ? ` (${a.applied.notInLibrary} not in this library)` : ''}</Pill>;
  if (a.applied?.pending) return <Pill tone="warn">{a.applied.pending} still being looked up</Pill>;
  return <Pill tone="warn">{a.profile.linkedToPlex ? 'With their next sync' : 'Bringing in…'}</Pill>;
}

export default function PlexHistory() {
  usePageTitle('Plex history');
  const q = useQuery({
    queryKey: KEY,
    queryFn: ({ signal }) => api.get<Status>('/admin/plex-history', undefined, signal),
    refetchInterval: (x) => (x.state.data?.import?.running || x.state.data?.accounts.some((a) => a.profile && !a.appliedAt && !a.applied?.error) ? 3000 : false),
  });
  const [path, setPath] = useState('');
  useEffect(() => {
    if (q.data && !path) setPath(q.data.import?.path ?? SUGGESTED);
  }, [q.data, path]);
  const run = useAct((p: string) => api.post('/admin/plex-history/import', { path: p }), [KEY], 'Reading the Plex database…');
  const assign = useAct(({ id, profileId }: { id: number; profileId: number | null }) => api.put(`/admin/plex-history/accounts/${id}`, { profileId }), [KEY], 'Saved.');
  return (
    <>
      <PageHeader
        title="Plex history"
        subtitle="Bring watch history across from an old Plex Media Server, for everyone who watched on it. Plex doesn’t need to be running: Tachyon reads its database file. People who link their own Plex account in Settings get their rows automatically (matched by Plex account); assign the rest here."
      />
      <Card title="Old Plex database">
        <form className="ad-form" onSubmit={(e) => { e.preventDefault(); run.mutate(path.trim()); }}>
          <Field label="Database file" hint="com.plexapp.plugins.library.db (copy its -wal file beside it too), somewhere this server can read. It’s only read, never changed.">
            <input className="ad-input" value={path} onChange={(e) => setPath(e.target.value)} autoComplete="off" spellCheck={false} />
          </Field>
          <div className="ad-form-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={run.isPending || !!q.data?.import?.running || !path.trim()}>
              {q.data?.import?.running ? 'Reading…' : q.data?.import?.result ? 'Read again' : 'Read database'}
            </button>
            {q.data?.import?.error && <Pill tone="bad">{q.data.import.error}</Pill>}
            {q.data?.import?.result && !q.data.import.running && (
              <Pill tone="ok">{q.data.import.result.plays} watched or in-progress rows across {q.data.import.result.accounts} accounts</Pill>
            )}
          </div>
        </form>
      </Card>
      <Card title="Plex accounts in that database" pad={false}>
        <Async q={q}>
          {(d) => (
            <DataTable
              caption="Plex accounts and who gets their history"
              rows={d.accounts}
              rowKey={(a) => String(a.id)}
              empty={<Empty>Read a database to see who watched on it.</Empty>}
              columns={[
                { key: 'name', header: 'Plex account', cell: (a) => <>{a.name || `Account ${a.id}`}{a.id === 1 && <span className="ad-muted"> (server owner)</span>}</> },
                { key: 'w', header: 'Watched', align: 'right', cell: (a) => a.watched.toLocaleString() },
                { key: 'p', header: 'In progress', align: 'right', cell: (a) => a.inProgress.toLocaleString() },
                {
                  key: 'to',
                  header: 'Goes to',
                  cell: (a) => (
                    <select
                      className="ad-input focusable"
                      aria-label={`Profile for ${a.name || a.id}`}
                      value={a.profile?.id ?? ''}
                      onChange={(e) => assign.mutate({ id: a.id, profileId: e.target.value ? Number(e.target.value) : null })}
                    >
                      <option value="">Nobody</option>
                      {d.profiles.map((p) => (
                        <option key={p.id} value={p.id}>{p.user} › {p.name}{p.plexUsername ? ` (Plex: ${p.plexUsername})` : ''}</option>
                      ))}
                    </select>
                  ),
                },
                { key: 's', header: 'Status', cell: state },
              ]}
            />
          )}
        </Async>
      </Card>
    </>
  );
}
