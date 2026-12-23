import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { fmtBytes } from '../lib/format';
import { cacheStateLabel, cacheTone, comingNext, copyErrorText, gbFromInput, keepAction, limitParts, useCopyJobs, useKeepCopy, useLocalCopies, useSaveCopySettings, type CopyOverview, type LocalCopy } from './copy';
import { fmtRelative } from './format';
import { useToast } from './toast';
import { Async, Card, Empty, Field, Pill, Stat, TableWrap, Toggle } from './ui';

/** Admin > Copies: the automatic local cache (settings and status), what is on local disk and why, what comes next, and what was cleaned up. */

export function AutoCacheCard({ o }: { o: CopyOverview }) {
  const toast = useToast();
  const save = useSaveCopySettings();
  const a = o.settings.autoCache;
  const st = o.autoCache ?? null;
  const [limit, setLimit] = useState(limitParts(a?.limitGb).value);
  const [unit, setUnit] = useState<'GB' | 'TB'>(limitParts(a?.limitGb).unit);
  const [freeGb, setFreeGb] = useState(String(a?.keepFreeGb ?? 500));
  const [freePct, setFreePct] = useState(String(a?.keepFreePercent ?? 5));
  const [days, setDays] = useState(String(a?.staleDays ?? 30));
  useEffect(() => {
    const p = limitParts(a?.limitGb);
    setLimit(p.value);
    setUnit(p.unit);
    setFreeGb(String(a?.keepFreeGb ?? 500));
    setFreePct(String(a?.keepFreePercent ?? 5));
    setDays(String(a?.staleDays ?? 30));
  }, [a]);
  // An older server knows nothing of the cache: say so rather than show dead controls.
  if (!a) return null;
  const done = (msg: string) => ({ onSuccess: () => toast.success(msg), onError: (e: unknown) => toast.error(copyErrorText(e)) });
  const submit = () => {
    const limitGb = gbFromInput(limit, unit);
    if (limitGb === 'bad') return toast.error('Size limit: a number, or empty for no limit besides the free space.');
    const kf = Number(freeGb);
    if (!isFinite(kf) || kf < 0) return toast.error('Free space to keep: a number of GB, 0 or more.');
    const kp = Number(freePct);
    if (!isFinite(kp) || kp < 0 || kp > 50) return toast.error('Free space to keep: a share of the disk from 0 to 50 percent.');
    const d = Number(days);
    if (!Number.isInteger(d) || d < 1 || d > 3650) return toast.error('Untouched for: a whole number of days from 1 to 3650.');
    save.mutate({ autoCache: { limitGb, keepFreeGb: kf, keepFreePercent: kp, staleDays: d } }, done('Saved.'));
  };
  const turn = (enabled: boolean) => save.mutate({ autoCache: { enabled } }, done(enabled ? 'The automatic cache is on.' : 'The automatic cache is off.'));
  return (
    <Card title="Automatic local cache" actions={<Pill tone={cacheTone(a.enabled ? st?.state : 'off')}>{a.enabled ? cacheStateLabel(st?.state ?? 'idle') : 'Off'}</Pill>}>
      <p className="ad-hint">
        Fills the local destination by itself with what is likely to be watched soon (the next episodes of shows people are watching, what is playing now, watchlists, each profile's top picks, new episodes), and removes what is no longer needed.
        Copies you make by hand are kept and never cleaned up. Copies go into the destination chosen under Local media above.
      </p>
      <Toggle checked={a.enabled} disabled={save.isPending || (!a.enabled && !o.settings.destination)} onChange={turn} label="Fill and clean up the local cache automatically" description={o.settings.destination ? 'Off by default.' : 'Choose a destination under Local media first.'} />
      {a.enabled && st && st.message && (
        <p className={`ad-hint ${st.state === 'diskLow' || st.state === 'noDisk' ? 'ad-err' : ''}`} role={st.state === 'diskLow' ? 'alert' : undefined}>
          {st.message}
          {st.checkedAt ? ` Checked ${fmtRelative(st.checkedAt)}.` : ''}
        </p>
      )}
      {a.enabled && st && (
        <div className="ad-stats">
          <Stat label="Cached" value={fmtBytes(st.cachedBytes, 1)} hint={st.limitBytes ? `of ${fmtBytes(st.limitBytes, 0)} allowed` : 'no size limit'} />
          <Stat label="Kept by hand" value={fmtBytes(st.keptBytes, 1)} hint="never cleaned up" />
          <Stat label="Free on the disk" value={st.freeBytes === null ? 'Unknown' : fmtBytes(st.freeBytes, 0)} hint={st.reserveBytes ? `${fmtBytes(st.reserveBytes, 0)} is kept free` : undefined} tone={st.state === 'diskLow' ? 'bad' : undefined} />
          <Stat label="Copying now" value={st.active} hint={st.removed ? `${st.removed} cleaned up last round` : undefined} />
        </div>
      )}
      <div className="ad-form-row">
        <Field label="Most the cache may use" hint="Cached copies only. Empty: only the free space below limits it.">
          <span className="ad-inline">
            <input className="ad-input focusable" inputMode="decimal" value={limit} placeholder="No limit" aria-label="Most the cache may use" onChange={(e) => setLimit(e.target.value)} />
            <select className="ad-input focusable" value={unit} aria-label="Unit" onChange={(e) => setUnit(e.target.value as 'GB' | 'TB')}>
              <option value="GB">GB</option>
              <option value="TB">TB</option>
            </select>
          </span>
        </Field>
        <Field label="Always keep free (GB)" hint="Or the share below, whichever is bigger.">
          <input className="ad-input focusable" inputMode="decimal" value={freeGb} onChange={(e) => setFreeGb(e.target.value)} />
        </Field>
        <Field label="Always keep free (% of the disk)">
          <input className="ad-input focusable" inputMode="decimal" value={freePct} onChange={(e) => setFreePct(e.target.value)} />
        </Field>
        <Field label="Clean up shows untouched for (days)" hint="Nobody has watched the show for this long: its cached episodes go.">
          <input className="ad-input focusable" inputMode="numeric" value={days} onChange={(e) => setDays(e.target.value)} />
        </Field>
      </div>
      <div className="ad-actions">
        <button type="button" className="btn btn-primary focusable" disabled={save.isPending} onClick={submit}>Save</button>
      </div>
    </Card>
  );
}

function CopyRow({ c }: { c: LocalCopy }) {
  const toast = useToast();
  const keep = useKeepCopy();
  const act = keepAction(c.kind);
  return (
    <tr>
      <td>
        <Link to={`/title/${c.titleId}`} className="focusable"><strong>{c.label}</strong></Link>
        {c.source && <div className="ad-muted">from {c.source}</div>}
      </td>
      <td><Pill tone={c.kind === 'kept' ? 'ok' : 'accent'}>{c.kind === 'kept' ? 'Kept' : 'Cached'}</Pill></td>
      <td>{c.reason}</td>
      <td>{fmtBytes(c.bytes, 1)}</td>
      <td>{c.lastPlayed ? fmtRelative(c.lastPlayed) : <span className="ad-muted">Not played</span>}</td>
      <td>
        <button type="button" className="btn btn-sm focusable" disabled={keep.isPending} aria-label={`${act.label}: ${c.label}`} onClick={() => keep.mutate({ fileId: c.fileId, kept: act.kept }, { onError: (e) => toast.error(copyErrorText(e)) })}>
          {act.label}
        </button>
      </td>
    </tr>
  );
}

/** What is on local disk because of a copy, kept or cached, and why. */
export function LocalCopiesCard() {
  const q = useLocalCopies();
  return (
    <Card title="On local disk" pad={false}>
      <Async q={q}>
        {(list) =>
          list.length === 0 ? (
            <Empty>Nothing copied yet. Copies made by hand and by the automatic cache show up here, each with the reason it is there.</Empty>
          ) : (
            <TableWrap>
              <table className="ad-table">
                <caption className="sr-only">Copies on local disk</caption>
                <thead><tr><th scope="col">Title</th><th scope="col">Kind</th><th scope="col">Why</th><th scope="col">Size</th><th scope="col">Last played</th><th scope="col"><span className="sr-only">Keep</span></th></tr></thead>
                <tbody>{list.map((c) => <CopyRow key={c.fileId} c={c} />)}</tbody>
              </table>
            </TableWrap>
          )
        }
      </Async>
    </Card>
  );
}

/** What the cache will copy next, best first. */
export function ComingNextCard() {
  const q = useCopyJobs();
  return (
    <Card title="Coming next" pad={false}>
      <Async q={q}>
        {(jobs) => {
          const next = comingNext(jobs);
          return next.length === 0 ? (
            <Empty>Nothing waiting. The cache looks again every few minutes.</Empty>
          ) : (
            <TableWrap>
              <table className="ad-table">
                <caption className="sr-only">Copies the automatic cache will make next</caption>
                <thead><tr><th scope="col">Title</th><th scope="col">Why</th><th scope="col">From</th><th scope="col">Size</th><th scope="col">State</th></tr></thead>
                <tbody>
                  {next.map((j) => (
                    <tr key={j.id}>
                      <td><Link to={`/title/${j.titleId}`} className="focusable"><strong>{j.label}</strong></Link></td>
                      <td>{j.reason}</td>
                      <td>{j.source}</td>
                      <td>{fmtBytes(j.bytesTotal, 1)}</td>
                      <td>{j.status === 'running' ? 'Copying' : j.note ?? 'Waiting its turn'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </TableWrap>
          );
        }}
      </Async>
    </Card>
  );
}

/** What the cache removed lately, and why. */
export function CleanedUpCard({ o }: { o: CopyOverview }) {
  const list = o.cleanedUp ?? [];
  return (
    <Card title="Cleaned up recently" pad={false}>
      {list.length === 0 ? (
        <Empty>Nothing yet. The cache removes a cached copy when nobody needs it any more or when it needs the space; after that the remote copy plays again.</Empty>
      ) : (
        <TableWrap>
          <table className="ad-table">
            <caption className="sr-only">Cached copies removed lately</caption>
            <thead><tr><th scope="col">Title</th><th scope="col">Why</th><th scope="col">Size</th><th scope="col">When</th></tr></thead>
            <tbody>
              {list.map((c, i) => (
                <tr key={`${c.at}-${i}`}>
                  <td><strong>{c.label}</strong></td>
                  <td>{c.why}</td>
                  <td>{fmtBytes(c.bytes, 1)}</td>
                  <td>{fmtRelative(c.at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableWrap>
      )}
    </Card>
  );
}
