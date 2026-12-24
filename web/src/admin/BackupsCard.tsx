import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';
import { fmtBytes } from '../lib/format';
import { useAct } from './api';
import { Card, Pill } from './ui';

export interface Backups {
  dir: string;
  running: boolean;
  lastError: string | null;
  items: { name: string; bytes: number; at: string }[];
}

const key = ['admin', 'backups'];

/** Settings > Backups: the backups there are, and making one now. */
export function BackupsCard() {
  const q = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => api.get<Backups>('/admin/backups', undefined, signal),
    refetchInterval: (query) => (query.state.data?.running ? 2000 : false),
  });
  const now = useAct(() => api.post('/admin/backups'), [key], 'Making a backup in the background.');
  const d = q.data;
  if (!d) return null;
  return (
    <Card
      title="Database backups"
      actions={<button type="button" className="btn btn-sm focusable" disabled={d.running || now.isPending} onClick={() => now.mutate(undefined)}>{d.running ? 'Backing up…' : 'Back up now'}</button>}
    >
      <p className="ad-note">Kept in <span className="ad-mono">{d.dir}</span>. To put one back, stop Tachyon and run <span className="ad-mono">tachyon -c tachyon.toml restore-backup &lt;file&gt;</span>.</p>
      {d.lastError && <p className="ad-note" role="alert"><Pill tone="bad">The last backup failed</Pill> {d.lastError}</p>}
      {d.items.length === 0 ? (
        <p className="ad-muted">None yet. The first one is made about ten minutes after Tachyon starts.</p>
      ) : (
        <ul className="ad-small">
          {d.items.map((b) => <li key={b.name}>{new Date(b.at).toLocaleString()} <span className="ad-muted">{fmtBytes(b.bytes, 1)}</span></li>)}
        </ul>
      )}
    </Card>
  );
}
