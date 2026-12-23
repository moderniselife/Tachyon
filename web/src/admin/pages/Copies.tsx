import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { fmtBytes } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { actionsFor, copyErrorText, useClearFinishedCopies, useCopyAction, useCopyJobs, useCopyOverview, useSaveCopySettings, type CopyJob, type CopyOverview, type CopyStatus } from '../copy';
import { AutoCacheCard, CleanedUpCard, ComingNextCard, LocalCopiesCard } from '../AutoCache';
import { useToast } from '../toast';
import { Async, Card, Field, PageHeader, PercentBar, Pill, Stat, TableWrap } from '../ui';
import type { Tone } from '../format';

const TONE: Record<CopyStatus, Tone> = { queued: 'muted', running: 'accent', paused: 'warn', done: 'ok', failed: 'bad', cancelled: 'muted' };

function Destination({ o }: { o: CopyOverview }) {
  const toast = useToast();
  const save = useSaveCopySettings();
  const s = o.settings;
  const [dest, setDest] = useState(s.destination ?? '');
  const [newRoot, setNewRoot] = useState('');
  const [movies, setMovies] = useState(s.moviesFolder);
  const [shows, setShows] = useState(s.showsFolder);
  const [conc, setConc] = useState(String(s.concurrency));
  const [cap, setCap] = useState(s.bandwidthMbps ? String(s.bandwidthMbps) : '');
  const [libs, setLibs] = useState<Record<string, string>>(s.libraryFolders);
  useEffect(() => {
    setDest(s.destination ?? '');
    setMovies(s.moviesFolder);
    setShows(s.showsFolder);
    setConc(String(s.concurrency));
    setCap(s.bandwidthMbps ? String(s.bandwidthMbps) : '');
    setLibs(s.libraryFolders);
  }, [s]);
  const submit = () => {
    const capNum = cap.trim() === '' ? null : Number(cap);
    if (capNum !== null && (!isFinite(capNum) || capNum < 0)) return toast.error('Bandwidth cap: a number of MB/s, or empty for no limit.');
    const c = Number(conc);
    if (!Number.isInteger(c) || c < 1 || c > 16) return toast.error('Files at a time: a whole number from 1 to 16.');
    save.mutate(
      {
        ...(newRoot.trim() ? { newRoot: newRoot.trim() } : dest ? { destination: dest } : {}),
        moviesFolder: movies,
        showsFolder: shows,
        libraryFolders: libs,
        concurrency: c,
        bandwidthMbps: capNum,
      },
      {
        onSuccess: (r) => {
          setNewRoot('');
          toast.success(r.restartRequired ? 'Saved. Restart Tachyon so the new folder starts serving; copies wait until then.' : 'Saved.');
        },
        onError: (e) => toast.error(copyErrorText(e)),
      },
    );
  };
  return (
    <Card title="Local media" actions={s.destination ? <Pill tone={o.destinationRunning ? 'ok' : 'warn'}>{o.destinationRunning ? `Copying into ${s.destination}` : 'Waiting for a restart'}</Pill> : <Pill tone="warn">Not set up</Pill>}>
      <p className="ad-hint">Copies go into a local source, laid out the way Plex and Jellyfin expect: <code>Movies/Title (Year)/Title (Year).mkv</code> and <code>TV/Show (Year)/Season 01/Show (Year) - S01E01 - Name.mkv</code>. Once a file is copied, the remote copy is hidden from play and from the version list until the local file is deleted or goes missing; it stays under "More ways to watch".</p>
      <div className="ad-form-row">
        <Field label="Destination" hint="An existing local source (a folder on this machine).">
          <select className="ad-input focusable" value={dest} onChange={(e) => setDest(e.target.value)} aria-label="Destination source">
            <option value="">Not set</option>
            {o.localSources.map((l) => <option key={l.name} value={l.name}>{l.name}{l.root ? ` (${l.root})` : ''}</option>)}
          </select>
        </Field>
        <Field label="Or a new local folder" hint="Added as a source named local-media. Needs a restart to start serving.">
          <input className="ad-input focusable" value={newRoot} placeholder="/mnt/media" onChange={(e) => setNewRoot(e.target.value)} />
        </Field>
        <Field label="Movies folder"><input className="ad-input focusable" value={movies} onChange={(e) => setMovies(e.target.value)} /></Field>
        <Field label="TV folder"><input className="ad-input focusable" value={shows} onChange={(e) => setShows(e.target.value)} /></Field>
        {o.libraries.map((l) => (
          <Field key={l.id} label={`Folder for the ${l.name} library`} hint={l.kind === 'anime' ? 'Anime libraries use Anime when this is empty.' : 'Empty: the movies or TV folder.'}>
            <input className="ad-input focusable" value={libs[l.id] ?? ''} onChange={(e) => setLibs({ ...libs, [l.id]: e.target.value })} />
          </Field>
        ))}
        <Field label="Files at a time from one source" hint="1 is kind to a friend's WebDAV or a debrid account.">
          <input className="ad-input focusable" inputMode="numeric" value={conc} onChange={(e) => setConc(e.target.value)} />
        </Field>
        <Field label="Bandwidth cap (MB/s)" hint="Empty: no limit. Shared by every copy.">
          <input className="ad-input focusable" inputMode="decimal" value={cap} placeholder="No limit" onChange={(e) => setCap(e.target.value)} />
        </Field>
      </div>
      <div className="ad-actions">
        <button type="button" className="btn btn-primary focusable" disabled={save.isPending} onClick={submit}>Save</button>
      </div>
    </Card>
  );
}

function JobRow({ j }: { j: CopyJob }) {
  const toast = useToast();
  const act = useCopyAction();
  return (
    <tr>
      <td>
        <Link to={`/title/${j.titleId}`} className="focusable"><strong>{j.label}</strong></Link>
        <div className="ad-muted ad-mono" title={j.destPath}>{j.destPath}</div>
        {j.kind === 'cached' && <div className="ad-hint">Cache: {j.reason || 'picked automatically'}</div>}
        {j.error && <div className="ad-err" role="alert">{j.error}</div>}
        {j.note && j.status === 'queued' && <div className="ad-hint">{j.note}</div>}
      </td>
      <td>{j.source}</td>
      <td><Pill tone={TONE[j.status]}>{j.status}</Pill></td>
      <td className="copy-progress">
        <PercentBar value={j.progress * 100} label={`${j.label} copy progress`} />
        <span className="ad-muted">{fmtBytes(j.bytesDone, 1)} of {fmtBytes(j.bytesTotal, 1)}</span>
      </td>
      <td>
        <div className="ad-row-actions">
          {actionsFor(j.status).map((a) => (
            <button key={a} type="button" className="btn btn-sm focusable" disabled={act.isPending} onClick={() => act.mutate({ id: j.id, action: a }, { onError: (e) => toast.error(copyErrorText(e)) })}>
              {a[0].toUpperCase() + a.slice(1)}
            </button>
          ))}
        </div>
      </td>
    </tr>
  );
}

export default function Copies() {
  usePageTitle('Copies');
  const o = useCopyOverview();
  const jobs = useCopyJobs();
  const clear = useClearFinishedCopies();
  const toast = useToast();
  const counts = o.data?.counts ?? {};
  const n = (s: string) => counts[s]?.jobs ?? 0;
  return (
    <>
      <PageHeader title="Copies" subtitle="Pull movies and shows from a remote source (WebDAV, debrid) onto local disk, by hand or with the automatic cache. Each file is one long download that resumes where it stopped, one file at a time per source, and it steps aside while anyone is watching from that source, or the source says slow down." />
      <Async q={o}>{(d) => <Destination o={d} />}</Async>
      <Async q={o}>{(d) => <AutoCacheCard o={d} />}</Async>
      <LocalCopiesCard />
      <ComingNextCard />
      <Async q={o}>{(d) => <CleanedUpCard o={d} />}</Async>
      <div className="ad-stats">
        <Stat label="Running" value={n('running')} />
        <Stat label="Queued" value={n('queued') + n('paused')} />
        <Stat label="Done" value={n('done')} />
        <Stat label="Failed" value={n('failed')} tone={n('failed') ? 'bad' : undefined} />
      </div>
      <Card
        title="Copies"
        pad={false}
        actions={<button type="button" className="btn btn-sm focusable" disabled={clear.isPending || (n('done') + n('failed') + n('cancelled')) === 0} onClick={() => clear.mutate(undefined, { onSuccess: (r) => toast.success(`Removed ${r.removed} finished.`) })}>Clear finished</button>}
      >
        <Async q={jobs}>
          {(list) =>
            list.length === 0 ? (
              <p className="ad-muted ad-pad">Nothing copied yet. Open a movie, show or episode and choose "Copy to local storage".</p>
            ) : (
              <TableWrap>
                <table className="ad-table">
                  <caption className="sr-only">Copy jobs</caption>
                  <thead><tr><th scope="col">Title</th><th scope="col">From</th><th scope="col">Status</th><th scope="col">Progress</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
                  <tbody>{list.map((j) => <JobRow key={j.id} j={j} />)}</tbody>
                </table>
              </TableWrap>
            )
          }
        </Async>
      </Card>
    </>
  );
}
