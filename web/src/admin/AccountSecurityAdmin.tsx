import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../api/client';
import { sessionLabel, type SessionInfo } from '../components/AccountSecurity';
import { fmtDateTime, fmtRelative } from './format';
import { useToast } from './toast';
import { Async, Card, DataTable, Empty, type Column } from './ui';

/** Where a user is signed in, with "sign out everywhere" (for a lost phone or a shared password). */
export function UserSessions({ userId }: { userId: string }) {
  const qc = useQueryClient();
  const toast = useToast();
  const q = useQuery({ queryKey: ['admin', 'user-sessions', userId], queryFn: () => api.get<{ items: SessionInfo[] }>(`/admin/users/${encodeURIComponent(userId)}/sessions`) });
  const out = useMutation({
    mutationFn: () => api.del<{ signedOut: number }>(`/admin/users/${encodeURIComponent(userId)}/sessions`),
    onSuccess: (r) => { toast.success(`Signed out of ${r.signedOut} ${r.signedOut === 1 ? 'session' : 'sessions'}.`); qc.invalidateQueries({ queryKey: ['admin', 'user-sessions', userId] }); },
    onError: () => toast.error('Could not sign them out.'),
  });
  const items = q.data?.items ?? [];
  return (
    <section className="ad-subsection" aria-labelledby="ss-h">
      <h3 id="ss-h">Signed in</h3>
      {q.isLoading ? <p className="ad-muted">Loading…</p> : items.length === 0 ? <p className="ad-muted">Not signed in anywhere.</p> : (
        <ul className="ad-session-list">
          {items.map((s) => <li key={s.id}><strong>{sessionLabel(s)}</strong> <span className="ad-muted">{s.ip ?? ''} · active {fmtRelative(s.lastSeenAt)}</span></li>)}
        </ul>
      )}
      <div className="ad-inline">
        <button type="button" className="btn focusable" disabled={out.isPending || items.length === 0} onClick={() => out.mutate()}>Sign out everywhere</button>
      </div>
    </section>
  );
}

interface SecurityEvent { at: string; userId: string | null; username: string | null; event: string; ip: string | null; client: string | null; detail: string | null }

const EVENT_TEXT: Record<string, string> = {
  sign_in: 'Signed in', sign_in_failed: 'Sign-in refused', signed_out: 'Signed out', signed_out_device: 'Signed out a device',
  signed_out_others: 'Signed out other devices', signed_out_by_admin: 'Signed out by an admin', password_changed: 'Changed password',
  password_change_failed: 'Wrong current password', password_reset_by_admin: 'Password reset by an admin',
  two_factor_on: 'Turned on two-step sign-in', two_factor_off: 'Turned off two-step sign-in', signed_up: 'Signed up', set_up: 'Created the admin account',
};

const COLS: Column<SecurityEvent>[] = [
  { key: 'at', header: 'When', label: 'When', cell: (e) => <span title={fmtDateTime(e.at)}>{fmtRelative(e.at)}</span> },
  { key: 'who', header: 'Who', label: 'Who', cell: (e) => e.username ?? '—' },
  { key: 'event', header: 'What', label: 'What', cell: (e) => <>{EVENT_TEXT[e.event] ?? e.event}{e.detail ? <span className="ad-muted"> ({e.detail})</span> : null}</> },
  { key: 'from', header: 'From', label: 'From', cell: (e) => <span className="ad-muted">{[e.client, e.ip].filter(Boolean).join(', ') || '—'}</span> },
];

/** The last 500 sign-in events: successes, failures, lockouts and account changes. */
export function SecurityLog() {
  const q = useQuery({ queryKey: ['admin', 'security-log'], queryFn: () => api.get<{ items: SecurityEvent[] }>('/admin/security-log').then((r) => r.items), refetchInterval: 60_000 });
  return (
    <Card title="Sign-in activity" pad={false}>
      <Async q={q}>{(rows) => <DataTable columns={COLS} rows={rows} rowKey={(e) => `${e.at}-${e.event}-${e.username ?? ''}`} caption="Sign-in activity" empty={<Empty>Nothing yet.</Empty>} />}</Async>
    </Card>
  );
}
