import { useState } from 'react';
import { Link } from 'react-router-dom';
import {
  importStatus,
  isBusy,
  looksLikePlaylistLink,
  SYNC_CHOICES,
  useImports,
  useSetSyncMode,
  useStartImport,
  useStopImport,
  type PlaylistImport,
  type SyncMode,
} from '../../api/playlistImport';
import { ApiError } from '../../api/client';

export function ImportRow({ i }: { i: PlaylistImport }) {
  const setMode = useSetSyncMode();
  const stop = useStopImport();
  const [open, setOpen] = useState(false);
  const p = i.progress;
  const pct = p.total > 0 ? Math.round((p.ready / p.total) * 100) : 0;
  return (
    <li className="mpl-import">
      <div className="mpl-import-head">
        <Link to={`/music/playlist/${i.playlistId}`} className="focusable"><strong>{i.title ?? 'Imported playlist'}</strong></Link>
        <span className="mpl-import-state">{importStatus(i)}</span>
      </div>
      {p.total > 0 && (
        <>
          <div className="mpl-progress" role="progressbar" aria-valuemin={0} aria-valuemax={p.total} aria-valuenow={p.ready} aria-label="Songs ready"><i style={{ width: `${pct}%` }} /></div>
          <p>{i.progressText}</p>
        </>
      )}
      {i.limitMessage && <p className="mpl-import-limit" role="status">{i.limitMessage}</p>}
      {i.truncated && <p className="ad-muted">Only the first {i.maxTracks} songs were taken.</p>}
      {i.state !== 'failed' && i.error && <p className="ad-muted">{i.error}</p>}
      <label className="mpl-import-sync">
        Keep in sync{' '}
        <select className="pl-input focusable" value={i.syncMode} disabled={setMode.isPending} onChange={(e) => setMode.mutate({ id: i.id, syncMode: e.target.value as SyncMode })}>
          {SYNC_CHOICES.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}
        </select>
      </label>
      <p className="ad-muted">{SYNC_CHOICES.find((c) => c.value === i.syncMode)?.hint}</p>
      {i.unmatched.length > 0 && (
        <>
          <button type="button" className="btn focusable" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? 'Hide' : 'Show'} {i.unmatched.length} not found</button>
          {open && (
            <ul className="mpl-unmatched">
              {i.unmatched.map((u) => (
                <li key={`${u.position}-${u.title}`}><strong>{u.artist ? `${u.artist} - ` : ''}{u.title}</strong> <span className="ad-muted">{u.reason}</span></li>
              ))}
            </ul>
          )}
        </>
      )}
      <button type="button" className="btn focusable" disabled={stop.isPending} onClick={() => { if (window.confirm('Stop importing? The playlist and the songs in it stay.')) stop.mutate(i.id); }}>
        {isBusy(i) || i.syncMode !== 'off' ? 'Stop importing' : 'Remove from this list'}
      </button>
    </li>
  );
}

/** "Import a playlist": paste a YouTube or YouTube Music link; the server does the rest. */
export function PlaylistImport() {
  const q = useImports();
  const start = useStartImport();
  const [url, setUrl] = useState('');
  const [mode, setMode] = useState<SyncMode>('off');
  const err = start.error instanceof ApiError ? start.error.message : start.isError ? 'Couldn\'t start the import. Try again.' : null;
  if (q.data && (!q.data.enabled || !q.data.youtube)) return null;
  return (
    <section className="mpl-import-box" aria-label="Import a playlist">
      <h2>Import a playlist</h2>
      <p className="ad-muted">Paste the link of a YouTube or YouTube Music playlist. Songs you have go in straight away; the rest are requested and join the playlist when they arrive.</p>
      <form
        className="mpl-new"
        onSubmit={(e) => {
          e.preventDefault();
          if (looksLikePlaylistLink(url)) start.mutate({ url: url.trim(), syncMode: mode }, { onSuccess: () => setUrl('') });
        }}
      >
        <label className="sr-only" htmlFor="mpl-import-url">Playlist link</label>
        <input id="mpl-import-url" className="pl-input focusable" placeholder="https://music.youtube.com/playlist?list=…" value={url} onChange={(e) => setUrl(e.target.value)} inputMode="url" />
        <label className="sr-only" htmlFor="mpl-import-mode">Keep in sync</label>
        <select id="mpl-import-mode" className="pl-input focusable" value={mode} onChange={(e) => setMode(e.target.value as SyncMode)}>
          {SYNC_CHOICES.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}
        </select>
        <button type="submit" className="btn focusable" disabled={!looksLikePlaylistLink(url) || start.isPending}>Import</button>
      </form>
      {url.trim() !== '' && !looksLikePlaylistLink(url) && <p className="ad-muted">That doesn't look like a YouTube playlist link.</p>}
      {err && <p role="alert" className="ad-err">{err}</p>}
      {q.data && <p className="ad-muted">Today: {q.data.limit.used} of {q.data.limit.daily} songs requested.</p>}
      <ul className="mpl-imports">{q.data?.imports.map((i) => <ImportRow key={i.id} i={i} />)}</ul>
    </section>
  );
}
