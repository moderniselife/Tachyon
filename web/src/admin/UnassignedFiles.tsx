import { useState } from 'react';
import { fmtBytes } from '../lib/format';
import { useAddRuleFor, useLeaveOut, useUnassigned } from './api';
import { fmtCount } from './format';
import { Card, Pill } from './ui';
import type { AdminLibrary, CopyGroup, UnassignedGroup } from './types';

const GUESS_LABEL: Record<NonNullable<UnassignedGroup['guess']>, string> = { shows: 'Shows', movies: 'Movies', music: 'Music', books: 'Books', courses: 'Courses' };

/** What the release parser saw in the folder, in words. */
export function guessWhy(g: UnassignedGroup): string {
  const c = g.counts;
  const parts: string[] = [];
  if (c.episodes) parts.push(`${fmtCount(c.episodes)} episodes`);
  if (c.movies) parts.push(`${fmtCount(c.movies)} films`);
  if (c.music) parts.push(`${fmtCount(c.music)} songs`);
  if (c.books) parts.push(`${fmtCount(c.books)} books`);
  if (c.courses) parts.push(`${fmtCount(c.courses)} course files`);
  return parts.join(', ');
}

const where = (g: Pick<UnassignedGroup, 'source' | 'pathPrefix'>) => (g.pathPrefix ? `${g.source}/${g.pathPrefix}` : g.source);

function GroupRow({ g, libraries }: { g: UnassignedGroup; libraries: AdminLibrary[] }) {
  const add = useAddRuleFor();
  const leave = useLeaveOut();
  const fitting = g.libraries.length || g.guess ? g.libraries : libraries.map((l) => ({ id: l.id, name: l.name, kind: l.kind }));
  const [lib, setLib] = useState(fitting[0]?.id ?? '');
  const busy = add.isPending || leave.isPending;
  const chosen = fitting.find((l) => l.id === lib);
  const addLabel = chosen ? `Add to ${chosen.name}` : g.guess && g.newLibraryName ? `Create ${g.newLibraryName} library` : null;
  const why = guessWhy(g);
  return (
    <li>
      <div>
        <strong>{where(g)}</strong>{' '}
        {g.guess ? <Pill tone="accent" title={why}>Looks like {GUESS_LABEL[g.guess]}</Pill> : <Pill>Can&apos;t tell what this is</Pill>}
        <p className="ad-hint">
          {fmtCount(g.files)} files ({fmtBytes(g.bytes, 1)}){why ? `: ${why}.` : '.'}
          {g.excludePrefixes.length ? ` Without ${g.excludePrefixes.join(', ')}, which have their own suggestion.` : ''}
        </p>
      </div>
      <div className="ad-row-actions">
        {fitting.length > 1 && (
          <select className="field ad-input" aria-label={`Library for ${where(g)}`} value={lib} onChange={(e) => setLib(e.target.value)}>
            {fitting.map((l) => <option key={l.id} value={l.id}>{l.name}</option>)}
          </select>
        )}
        {addLabel && (
          <button
            type="button"
            className="btn btn-primary focusable"
            disabled={busy}
            onClick={() => add.mutate(chosen ? { group: g, libraryId: chosen.id } : { group: g, kind: g.guess ?? undefined, name: g.newLibraryName ?? undefined })}
          >
            {add.isPending ? 'Adding…' : addLabel}
          </button>
        )}
        <button type="button" className="btn focusable" disabled={busy} onClick={() => leave.mutate({ source: g.source, pathPrefix: g.pathPrefix })}>Leave out</button>
      </div>
    </li>
  );
}

/** Files that are the same as ones a library has through another source: left out unless you say otherwise. */
function Copies({ copies }: { copies: { files: number; bytes: number; leftOut: { files: number }; groups: CopyGroup[] } }) {
  const leave = useLeaveOut();
  if (copies.files === 0) return null;
  return (
    <div className="ad-copies">
      <p className="ad-note"><strong>{fmtCount(copies.files)} copies found ({fmtBytes(copies.bytes, 1)})</strong>: files already in your library through another source. They are not counted as missing from a library.</p>
      <ul className="ad-suggest-list">
        {copies.groups.map((c) => (
          <li key={`${c.source}/${c.pathPrefix}`}>
            <div>
              <strong>{where(c)}</strong> <span className="ad-muted">{fmtCount(c.files)} copies ({fmtBytes(c.bytes, 1)}){c.via.length ? `, in your library through ${c.via.join(', ')}` : ''}</span>
            </div>
            {c.leftOut ? (
              <button type="button" className="btn btn-sm focusable" disabled={leave.isPending} onClick={() => leave.mutate({ source: c.source, pathPrefix: c.pathPrefix, copiesOnly: true, undo: true })}>Left out (undo)</button>
            ) : (
              <button type="button" className="btn btn-primary focusable" disabled={leave.isPending} onClick={() => leave.mutate({ source: c.source, pathPrefix: c.pathPrefix, copiesOnly: true })}>Leave out</button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Rules suggested for the files no library takes: add one to a library, or leave the folder out. */
export function UnassignedFiles({ libraries }: { libraries: AdminLibrary[] }) {
  const q = useUnassigned();
  const leave = useLeaveOut();
  const d = q.data;
  if (!d || (d.totals.files === 0 && d.copies.files === 0)) return null;
  const open = d.groups.filter((g) => !g.leftOut);
  const left = d.groups.filter((g) => g.leftOut);
  const t = d.totals;
  const notes: string[] = [];
  if (t.waitingForRefresh.files) notes.push(`${fmtCount(t.waitingForRefresh.files)} files already match a rule and wait for Refresh assignment`);
  if (t.leftOut.files) notes.push(`${fmtCount(t.leftOut.files)} left out`);
  return (
    <Card title="Files not in any library" className="ad-suggest">
      <p className="ad-note">
        {t.needRule.files > 0
          ? `${fmtCount(t.needRule.files)} files (${fmtBytes(t.needRule.bytes, 1)}) are not in any library. Pick a library for each folder below, or leave it out.`
          : 'Every file is in a library, or left out on purpose.'}
        {notes.length ? ` (${notes.join('; ')}.)` : ''}
      </p>
      <Copies copies={d.copies} />
      {open.length > 0 && <ul className="ad-suggest-list">{open.map((g) => <GroupRow key={`${g.source}/${g.pathPrefix}`} g={g} libraries={libraries} />)}</ul>}
      {d.moreGroups > 0 && <p className="ad-hint">{d.moreGroups} smaller folders are not listed. Add rules for the big ones first and this list refills.</p>}
      {left.length > 0 && (
        <details>
          <summary>Left out ({left.length})</summary>
          <ul className="ad-suggest-list">
            {left.map((g) => (
              <li key={`${g.source}/${g.pathPrefix}`}>
                <div><strong>{where(g)}</strong> <span className="ad-muted">{fmtCount(g.files)} files ({fmtBytes(g.bytes, 1)})</span></div>
                <button type="button" className="btn btn-sm focusable" disabled={leave.isPending} onClick={() => leave.mutate({ source: g.source, pathPrefix: g.pathPrefix, undo: true })}>Suggest again</button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </Card>
  );
}
