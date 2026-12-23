import { useState, type FormEvent } from 'react';
import { fmtBytes } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAddSuggestedLibrary, useAdminLibraries, useDeleteLibrary, useLibrarySuggestions, useRefreshLibraries, useSaveLibrary, useSyncSources } from '../api';
import { fmtCount, parseLines, ruleSummary } from '../format';
import { useSortable, type SortValue } from '../sort';
import { hasErrors, validateLibrary } from '../validate';
import { IEdit, IRefresh, ITrash } from '../icons';
import { Async, Card, Check, DataTable, Empty, Field, Fieldset, Modal, PageHeader, Pill, useConfirm, type Column } from '../ui';
import type { AdminLibrary, LibraryInput, LibraryRule } from '../types';

const KINDS: { value: AdminLibrary['kind']; label: string }[] = [
  { value: 'movies', label: 'Movies' },
  { value: 'shows', label: 'TV shows' },
  { value: 'anime', label: 'Anime' },
  { value: 'mixed', label: 'Mixed' },
  { value: 'courses', label: 'Courses' },
];

const blankRule = (): LibraryRule => ({ sources: [], pathPrefixes: [], excludePrefixes: [], all: false });

function RuleEditor({ rule, index, sources, error, onChange, onRemove, canRemove }: { rule: LibraryRule; index: number; sources: string[]; error: string | null; onChange: (r: LibraryRule) => void; onRemove: () => void; canRemove: boolean }) {
  // Prefixes are typed as lines and parsed on every keystroke, so keep the raw text beside the parsed list.
  const [prefixText, setPrefixText] = useState(rule.pathPrefixes.join('\n'));
  const [excludeText, setExcludeText] = useState(rule.excludePrefixes.join('\n'));
  return (
    <div className={`ad-rule ${error ? 'has-error' : ''}`}>
      <div className="ad-rule-head">
        <strong>Rule {index + 1}</strong>
        {canRemove && <button type="button" className="btn btn-sm focusable" onClick={onRemove}>Remove rule</button>}
      </div>
      <Fieldset legend="Sources" hint="Leave all unticked to match every source.">
        <div className="ad-checks">
          {sources.map((s) => (
            <Check key={s} checked={rule.sources.includes(s)} onChange={(on) => onChange({ ...rule, sources: on ? [...rule.sources, s] : rule.sources.filter((x) => x !== s) })}>{s}</Check>
          ))}
          {!sources.length && <span className="ad-muted">No sources are registered yet.</span>}
        </div>
      </Fieldset>
      <Field label="Path prefixes" hint="One per line. Whole folders, any case: movies, films/4k">
        <textarea className="field ad-textarea" rows={3} value={prefixText} onChange={(e) => { setPrefixText(e.target.value); onChange({ ...rule, pathPrefixes: parseLines(e.target.value) }); }} spellCheck={false} />
      </Field>
      <Field label="Exclude prefixes" hint="Files under these folders are never matched by this rule.">
        <textarea className="field ad-textarea" rows={2} value={excludeText} onChange={(e) => { setExcludeText(e.target.value); onChange({ ...rule, excludePrefixes: parseLines(e.target.value) }); }} spellCheck={false} />
      </Field>
      <Check checked={rule.all} onChange={(all) => onChange({ ...rule, all })}>Match everything not excluded (when no source or prefix is set)</Check>
      {error && <p className="ad-err" role="alert">{error}</p>}
    </div>
  );
}

function LibraryForm({ initial, sources, onClose }: { initial: AdminLibrary | null; sources: string[]; onClose: () => void }) {
  const save = useSaveLibrary();
  const [input, setInput] = useState<LibraryInput>(() => ({
    name: initial?.name ?? '',
    kind: initial?.kind ?? 'movies',
    rules: initial?.rules.length ? initial.rules.map((r) => ({ ...r })) : [blankRule()],
  }));
  const [shown, setShown] = useState(false);
  const errors = validateLibrary(input, sources);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    if (hasErrors(errors)) return;
    save.mutate({ id: initial?.id, input: { ...input, name: input.name.trim() } }, { onSuccess: onClose });
  };
  const setRule = (i: number, r: LibraryRule) => setInput((s) => ({ ...s, rules: s.rules.map((x, j) => (j === i ? r : x)) }));
  return (
    <Modal
      side
      title={initial ? `Edit ${initial.name}` : 'Add a library'}
      onClose={onClose}
      onSubmit={submit}
      wide
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button type="submit" className="btn btn-primary focusable" disabled={save.isPending}>{save.isPending ? 'Saving…' : initial ? 'Save changes' : 'Create library'}</button>
        </>
      }
    >
      <div className="ad-form-row">
        <Field label="Name" error={shown ? errors.name : null}><input className="field ad-input" value={input.name} onChange={(e) => setInput({ ...input, name: e.target.value })} autoFocus maxLength={80} required /></Field>
        <Field label="Kind">
          <select className="field ad-input" value={input.kind} onChange={(e) => setInput({ ...input, kind: e.target.value as AdminLibrary['kind'] })}>
            {KINDS.map((k) => <option key={k.value} value={k.value}>{k.label}</option>)}
          </select>
        </Field>
      </div>
      <p className="ad-hint">A file joins the first library (lowest id) with a rule that matches it. A rule matches when the file&apos;s source is ticked and its path starts with one of the prefixes.</p>
      {input.rules.map((r, i) => (
        <RuleEditor key={i} rule={r} index={i} sources={sources} error={shown ? errors.ruleErrors[i] ?? null : null} onChange={(nr) => setRule(i, nr)} onRemove={() => setInput((s) => ({ ...s, rules: s.rules.filter((_, j) => j !== i) }))} canRemove={input.rules.length > 1} />
      ))}
      {shown && errors.rules && <p className="ad-err" role="alert">{errors.rules}</p>}
      <button type="button" className="btn btn-sm focusable" onClick={() => setInput((s) => ({ ...s, rules: [...s.rules, blankRule()] }))}>Add another rule</button>
    </Modal>
  );
}

/** Folders on the sources that look like a library of their own (course folders such as misc/edu). */
function Suggestions({ libraries }: { libraries: AdminLibrary[] }) {
  const q = useLibrarySuggestions();
  const add = useAddSuggestedLibrary();
  if (!q.data?.length) return null;
  return (
    <Card title="Suggested libraries" className="ad-suggest">
      <ul className="ad-suggest-list">
        {q.data.map((s) => (
          <li key={`${s.source}/${s.pathPrefix}`}>
            <div>
              <strong>{s.name}</strong> <span className="ad-muted">from {s.source}/{s.pathPrefix}</span>
              <p className="ad-hint">{fmtCount(s.files)} files ({fmtBytes(s.bytes, 1)}) look like video courses.{s.currentLibrary ? ` They are in ${s.currentLibrary} now: adding this takes the folder out of it and moves them.` : ''} Course files never go to TMDB and never appear in Review.</p>
            </div>
            <button type="button" className="btn btn-primary focusable" disabled={add.isPending} onClick={() => add.mutate({ suggestion: s, libraries })}>{add.isPending ? 'Adding…' : `Add ${s.name} library`}</button>
          </li>
        ))}
      </ul>
    </Card>
  );
}

const value = (l: AdminLibrary, key: string): SortValue => (l as unknown as Record<string, SortValue>)[key];

export default function Libraries() {
  usePageTitle('Libraries');
  const q = useAdminLibraries();
  const del = useDeleteLibrary();
  const refresh = useRefreshLibraries();
  const sync = useSyncSources();
  const confirm = useConfirm();
  const [editing, setEditing] = useState<AdminLibrary | 'new' | null>(null);
  const { sorted, sort, toggle } = useSortable(q.data?.libraries, value);

  const columns: Column<AdminLibrary>[] = [
    { key: 'name', header: 'Library', sortable: true, cell: (l) => <strong>{l.name}</strong> },
    { key: 'kind', header: 'Kind', sortable: true, cell: (l) => <Pill>{KINDS.find((k) => k.value === l.kind)?.label ?? l.kind}</Pill> },
    { key: 'rules', header: 'Rules', cell: (l) => <ul className="ad-rules-list">{l.rules.map((r, i) => <li key={i}>{ruleSummary(r)}</li>)}</ul> },
    { key: 'titles', header: 'Titles', sortable: true, align: 'right', cell: (l) => fmtCount(l.titles) },
    { key: 'files', header: 'Files', sortable: true, align: 'right', cell: (l) => fmtCount(l.files) },
    { key: 'bytes', header: 'Size', sortable: true, align: 'right', cell: (l) => fmtBytes(l.bytes, 1) },
    {
      key: 'actions',
      header: <span className="sr-only">Actions</span>,
      label: '',
      align: 'right',
      cell: (l) => (
        <div className="ad-row-actions">
          <button type="button" className="icon-btn focusable" aria-label={`Edit ${l.name}`} onClick={() => setEditing(l)}><IEdit /></button>
          <button
            type="button"
            className="icon-btn ad-danger focusable"
            aria-label={`Delete ${l.name}`}
            onClick={async () => {
              const ok = await confirm({ title: `Delete ${l.name}?`, body: `Its ${fmtCount(l.titles)} titles stay in the catalog but are no longer in any library, and people lose this library from their access lists. Files on the sources are not touched.`, confirmLabel: 'Delete library', danger: true });
              if (ok) del.mutate(l.id);
            }}
          >
            <ITrash />
          </button>
        </div>
      ),
    },
  ];

  return (
    <>
      <PageHeader
        title="Libraries"
        subtitle="Which files belong to which library."
        actions={
          <>
            <button type="button" className="btn focusable" disabled={refresh.isPending} onClick={() => refresh.mutate()}><IRefresh size={18} />{refresh.isPending ? 'Refreshing…' : 'Refresh assignment'}</button>
            <button type="button" className="btn focusable" disabled={sync.isPending} onClick={() => sync.mutate(null)}>Re-sync all sources</button>
            <button type="button" className="btn btn-primary focusable" onClick={() => setEditing('new')}>Add library</button>
          </>
        }
      />
      <Async q={q}>
        {(d) => (
          <>
            <Suggestions libraries={d.libraries} />
            <Card pad={false}>
              <DataTable columns={columns} rows={sorted} rowKey={(l) => l.id} sort={sort} onSort={toggle} caption="Libraries" empty={<Empty action={<button type="button" className="btn btn-primary focusable" onClick={() => setEditing('new')}>Add library</button>}>No libraries yet. Add one to start sorting files into Movies, Shows and the like.</Empty>} />
            </Card>
            {d.unassigned && d.unassigned.files > 0 && (
              <p className="ad-note">{fmtCount(d.unassigned.files)} files ({fmtBytes(d.unassigned.bytes, 1)}) are not in any library. Add a rule that matches them, then choose Refresh assignment.</p>
            )}
            <p className="ad-note">Changing rules affects new files straight away. Use Refresh assignment to move titles that are already in the catalog.</p>
            {editing && <LibraryForm initial={editing === 'new' ? null : editing} sources={d.sources} onClose={() => setEditing(null)} />}
          </>
        )}
      </Async>
    </>
  );
}
