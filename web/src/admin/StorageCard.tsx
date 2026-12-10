import { useState, type FormEvent } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';
import { fmtBytes } from '../lib/format';
import { useAct } from './api';
import { Card, Field, PercentBar, Pill, useConfirm } from './ui';

export interface DataMoveStatus {
  phase: 'idle' | 'copying' | 'waiting' | 'switching' | 'done' | 'failed' | 'cancelled';
  from: string;
  to: string | null;
  copiedBytes: number;
  totalBytes: number;
  files: number;
  message: string | null;
}

export interface StorageInfo {
  dir: string;
  disk: { total: number; free: number } | null;
  move: DataMoveStatus;
  previous: string | null;
  inContainer: boolean;
}

const key = ['admin', 'storage'];
const running = (p: DataMoveStatus['phase']) => p === 'copying' || p === 'waiting' || p === 'switching';

/** The moving copy's progress, as words: what is happening and what happens next. */
export function moveLine(m: DataMoveStatus): string {
  switch (m.phase) {
    case 'copying':
      return m.totalBytes > 0
        ? `Copying to ${m.to}: ${fmtBytes(m.copiedBytes, 1)} of ${fmtBytes(m.totalBytes, 1)}. Pauses while someone is watching.`
        : m.message ?? `Copying to ${m.to}`;
    case 'waiting':
    case 'switching':
    case 'done':
    case 'failed':
    case 'cancelled':
      return m.message ?? '';
    default:
      return '';
  }
}

/** Settings > Storage: where the data folder is, and moving it to another disk. */
export function StorageCard() {
  const q = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => api.get<StorageInfo>('/admin/storage', undefined, signal),
    refetchInterval: (query) => (query.state.data && running(query.state.data.move.phase) ? 3000 : false),
  });
  const confirm = useConfirm();
  const start = useAct((to: string) => api.post<DataMoveStatus>('/admin/storage/move', { to }), [key], 'Copying in the background.');
  const cancel = useAct(() => api.del<DataMoveStatus>('/admin/storage/move'), [key], 'Move stopped.');
  const dropOld = useAct(() => api.del('/admin/storage/previous'), [key], 'Old data folder deleted.');
  const [to, setTo] = useState('');
  const d = q.data;
  if (!d) return null;
  const m = d.move;
  const busy = running(m.phase);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const target = to.trim();
    if (!target) return;
    const ok = await confirm({
      title: `Move the data folder to ${target}?`,
      body: 'Tachyon copies everything there in the background, pausing while anyone watches. Once nobody has watched anything for three minutes it copies what changed and restarts, which takes a few seconds. The old folder stays until you delete it here.',
      confirmLabel: 'Start moving',
    });
    if (ok) start.mutate(target, { onSuccess: () => setTo('') });
  };
  return (
    <Card title="Storage" actions={busy ? <Pill tone="accent">Moving</Pill> : undefined}>
      <p className="ad-note">
        Open indexes, start chunks, artwork, scrub previews and downloads live in <span className="ad-mono">{d.dir}</span>
        {d.disk && <> ({fmtBytes(d.disk.free, 1)} free of {fmtBytes(d.disk.total, 1)})</>}.
      </p>
      {busy || m.phase === 'done' || m.phase === 'failed' || m.phase === 'cancelled' ? (
        <div className="ad-stack-sm" role="status" aria-live="polite">
          {m.phase === 'copying' && m.totalBytes > 0 && <PercentBar value={Math.min(100, (m.copiedBytes / m.totalBytes) * 100)} label="Copied" />}
          <p className={m.phase === 'failed' ? 'ad-note is-error' : 'ad-note'}>{moveLine(m)}</p>
          {(m.phase === 'copying' || m.phase === 'waiting') && (
            <button type="button" className="btn btn-sm focusable" disabled={cancel.isPending} onClick={() => cancel.mutate(undefined)}>Stop moving</button>
          )}
        </div>
      ) : null}
      {!busy && (
        <form className="ad-form" onSubmit={submit} noValidate>
          <Field
            label="Move to another folder"
            hint={d.inContainer
              ? 'Tachyon runs in a container: the folder has to be mounted from the host first (for example -v /mnt/big/tachyon:/mnt/big/tachyon), or it would be lost.'
              : 'A folder on a bigger disk. It is created if it does not exist.'}
          >
            <input className="field ad-input ad-mono" value={to} onChange={(e) => setTo(e.target.value)} placeholder="/mnt/big/tachyon" spellCheck={false} autoComplete="off" />
          </Field>
          <div className="ad-form-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={!to.trim() || start.isPending}>{start.isPending ? 'Checking…' : 'Move data folder'}</button>
          </div>
        </form>
      )}
      {d.previous && !busy && (
        <div className="ad-form-actions">
          <span className="ad-note">The old data folder is still at <span className="ad-mono">{d.previous}</span>.</span>
          <button
            type="button"
            className="btn btn-sm btn-danger focusable"
            disabled={dropOld.isPending}
            onClick={async () => {
              if (await confirm({ title: `Delete ${d.previous}?`, body: 'Everything in it is a copy of what is now in use. This cannot be undone.', confirmLabel: 'Delete old folder', danger: true })) dropOld.mutate(undefined);
            }}
          >
            Delete old folder
          </button>
        </div>
      )}
    </Card>
  );
}
