import { useEffect, useMemo, useState } from 'react';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAdminCollections, useAdminLibraries, useBadgeConfig, useDeleteCollection, useOrderCollections, usePreview, useSaveBadges, useSaveCollection, useSyncTmdbCollections } from '../api';
import { useAiConfig, useSentenceRules } from '../ai';
import { formFromRules, parseList, rulesFromForm, shift, type RuleForm } from '../collections';
import { Async, Card, Check, DataTable, Empty, Field, Modal, PageHeader, Pill, useConfirm, useDebounced, type Column } from '../ui';
import type { AdminCollection, BadgeConfig, BadgeRule } from '../types';

const KINDS = [
  { id: 'smart', label: 'Smart (rules)' },
  { id: 'manual', label: 'Manual (hand picked)' },
  { id: 'tmdb', label: 'TMDB collection' },
] as const;

const BADGE_NAMES: Record<BadgeRule['badge'], string> = {
  'new-episode': 'New episode',
  'new-series': 'New series',
  'binge-ready': 'Binge ready',
  returning: 'Returning',
  ended: 'Ended',
};

function Preview({ kind, form, titleIds }: { kind: AdminCollection['kind']; form: RuleForm; titleIds: string[] }) {
  const rules = useMemo(() => rulesFromForm(form), [form]);
  const debounced = useDebounced({ rules, titleIds }, 400);
  const q = usePreview(kind, debounced.rules, debounced.titleIds);
  return (
    <div className="cl-preview" aria-live="polite">
      <strong>{q.data ? `${q.data.count} title${q.data.count === 1 ? '' : 's'} match` : 'Previewing...'}</strong>
      {q.error ? <span className="ad-err" role="alert">{q.error instanceof Error ? q.error.message : 'These rules are not valid.'}</span> : null}
      <ul className="cl-preview-list">
        {(q.data?.items ?? []).map((t) => (
          <li key={t.id}>{t.title}{t.year ? <span className="ad-muted"> ({t.year})</span> : null}</li>
        ))}
      </ul>
    </div>
  );
}

function Editor({ existing, onClose }: { existing?: AdminCollection; onClose: () => void }) {
  const libs = useAdminLibraries();
  const save = useSaveCollection();
  const [name, setName] = useState(existing?.name ?? '');
  const [description, setDescription] = useState(existing?.description ?? '');
  const [kind, setKind] = useState<AdminCollection['kind']>(existing?.kind ?? 'smart');
  const [pinned, setPinned] = useState(existing?.pinned ?? false);
  const [form, setForm] = useState<RuleForm>(formFromRules(existing?.rules));
  const [ids, setIds] = useState(existing?.titleIds.join(', ') ?? '');
  const ai = useAiConfig();
  const sentence = useSentenceRules();
  const [ask, setAsk] = useState('');
  const [note, setNote] = useState<string | null>(null);
  const aiOn = ai.data?.config.available.search === true;
  const describe = () =>
    sentence.mutate(ask.trim(), {
      onSuccess: (r) => {
        setKind('smart');
        setForm(formFromRules(r.rules as AdminCollection['rules']));
        setName((n) => n || r.name);
        setNote(r.explanation || `${r.count} titles match.`);
      },
    });
  const set = (k: keyof RuleForm) => (e: { target: { value: string } }) => setForm((f) => ({ ...f, [k]: e.target.value }));
  const titleIds = useMemo(() => parseList(ids), [ids]);
  const submit = () =>
    save.mutate(
      { id: existing?.id, input: { name: name.trim(), description: description.trim() || null, kind, pinned, rules: kind === 'manual' ? {} : rulesFromForm(form), titleIds: kind === 'manual' ? titleIds : [] } },
      { onSuccess: onClose },
    );
  return (
    <Modal
      wide
      title={existing ? `Edit ${existing.name}` : 'New collection'}
      onClose={onClose}
      onSubmit={(e) => { e.preventDefault(); submit(); }}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button type="submit" className="btn btn-primary focusable" disabled={!name.trim() || save.isPending}>{save.isPending ? 'Saving...' : 'Save'}</button>
        </>
      }
    >
      {!existing && aiOn && (
        <div className="cl-ai">
          <Field label="Describe it in a sentence" hint="The model turns it into the rules below, which you can still adjust. For example: 90s heist films we have not watched.">
            <div className="cl-ai-row">
              <input className="ad-input" value={ask} onChange={(e) => setAsk(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); if (ask.trim() && !sentence.isPending) describe(); } }} maxLength={300} />
              <button type="button" className="btn focusable" disabled={!ask.trim() || sentence.isPending} onClick={describe}>{sentence.isPending ? 'Thinking...' : 'Fill the rules'}</button>
            </div>
          </Field>
          {note && <p className="ad-hint" role="status">{note}</p>}
        </div>
      )}
      <div className="cl-grid">
        <Field label="Name"><input className="ad-input" value={name} onChange={(e) => setName(e.target.value)} required autoFocus /></Field>
        <Field label="Type">
          <select className="ad-input" value={kind} onChange={(e) => setKind(e.target.value as AdminCollection['kind'])} disabled={!!existing}>
            {KINDS.map((k) => <option key={k.id} value={k.id}>{k.label}</option>)}
          </select>
        </Field>
        <Field label="Description"><input className="ad-input" value={description} onChange={(e) => setDescription(e.target.value)} /></Field>
        <Check checked={pinned} onChange={setPinned}>Show as a row on Home</Check>
      </div>
      {kind === 'manual' ? (
        <Field label="Title ids" hint="Comma separated, in the order to show. Open a title and copy the number from its address.">
          <textarea className="ad-input cl-area" value={ids} onChange={(e) => setIds(e.target.value)} rows={3} />
        </Field>
      ) : (
        <div className="cl-grid">
          <Field label="Library">
            <select className="ad-input" value={form.library} onChange={set('library')}>
              <option value="">Any</option>
              {libs.data?.libraries.map((l) => <option key={l.id} value={l.id}>{l.name}</option>)}
            </select>
          </Field>
          <Field label="Kind">
            <select className="ad-input" value={form.kind} onChange={set('kind')}>
              <option value="">Movies and shows</option>
              <option value="movie">Movies</option>
              <option value="show">Shows</option>
            </select>
          </Field>
          <Field label="Genres" hint="Any of these"><input className="ad-input" value={form.genres} onChange={set('genres')} /></Field>
          <Field label="Networks or studios"><input className="ad-input" value={form.networks} onChange={set('networks')} /></Field>
          <Field label="Keywords"><input className="ad-input" value={form.keywords} onChange={set('keywords')} /></Field>
          <Field label="Show status" hint="e.g. Ended, Returning Series"><input className="ad-input" value={form.status} onChange={set('status')} /></Field>
          <Field label="Year from"><input className="ad-input" inputMode="numeric" value={form.yearMin} onChange={set('yearMin')} /></Field>
          <Field label="Year to"><input className="ad-input" inputMode="numeric" value={form.yearMax} onChange={set('yearMax')} /></Field>
          <Field label="Rating at least"><input className="ad-input" inputMode="decimal" value={form.ratingMin} onChange={set('ratingMin')} /></Field>
          <Field label="Rating at most"><input className="ad-input" inputMode="decimal" value={form.ratingMax} onChange={set('ratingMax')} /></Field>
          <Field label="Added within (days)"><input className="ad-input" inputMode="numeric" value={form.addedWithinDays} onChange={set('addedWithinDays')} /></Field>
          <Field label="Watched">
            <select className="ad-input" value={form.watched} onChange={set('watched')}>
              <option value="">Any</option>
              <option value="unwatched">Unwatched</option>
              <option value="in-progress">In progress</option>
              <option value="watched">Watched</option>
            </select>
          </Field>
          <Field label="Title matches (regex)"><input className="ad-input" value={form.titleRegex} onChange={set('titleRegex')} /></Field>
          {kind === 'tmdb' && <Field label="TMDB collection name"><input className="ad-input" value={form.tmdbCollection} onChange={set('tmdbCollection')} /></Field>}
          <Field label="Sort">
            <select className="ad-input" value={form.sort} onChange={set('sort')}>
              <option value="">Recently added</option>
              <option value="title">Title</option>
              <option value="year">Newest year</option>
              <option value="year-asc">Oldest year</option>
              <option value="rating">Rating</option>
              <option value="random">Random (daily)</option>
            </select>
          </Field>
          <Field label="Limit"><input className="ad-input" inputMode="numeric" value={form.limit} onChange={set('limit')} /></Field>
        </div>
      )}
      <Preview kind={kind} form={form} titleIds={titleIds} />
    </Modal>
  );
}

function BadgeEditor({ config, defaults }: { config: BadgeConfig; defaults: BadgeConfig }) {
  const save = useSaveBadges();
  const [draft, setDraft] = useState(config);
  useEffect(() => setDraft(config), [config]);
  const patch = (i: number, p: Partial<BadgeRule>) => setDraft((d) => ({ ...d, rules: d.rules.map((r, j) => (j === i ? { ...r, ...p } : r)) }));
  const numberOr = (v: string) => (v.trim() === '' ? null : Number(v));
  return (
    <Card title="Badge rules" actions={
      <>
        <button type="button" className="btn btn-sm focusable" onClick={() => setDraft(defaults)}>Reset to defaults</button>
        <button type="button" className="btn btn-sm btn-primary focusable" disabled={save.isPending} onClick={() => save.mutate(draft)}>Save</button>
      </>
    }>
      <p className="ad-hint">The first enabled rule that matches decides the badge on a show's card. "New" goes by air dates, not by when the files were added.</p>
      {draft.rules.map((r, i) => (
        <div className="cl-badge" key={r.badge}>
          <Check checked={r.enabled} onChange={(v) => patch(i, { enabled: v })}>{BADGE_NAMES[r.badge]}</Check>
          {(r.badge === 'new-episode' || r.badge === 'new-series') && (
            <Field label={r.badge === 'new-series' ? 'Premiered within (days)' : 'Aired within (days)'}><input className="ad-input" inputMode="numeric" value={r.withinDays ?? ''} onChange={(e) => patch(i, { withinDays: numberOr(e.target.value) })} /></Field>
          )}
          {r.badge === 'new-episode' && (
            <Field label="Days after the premiere"><input className="ad-input" inputMode="numeric" value={r.minGapDays ?? ''} onChange={(e) => patch(i, { minGapDays: numberOr(e.target.value) })} /></Field>
          )}
          {(r.badge === 'binge-ready' || r.badge === 'returning' || r.badge === 'ended') && (
            <Field label="Show status is one of"><input className="ad-input" value={(r.statuses ?? []).join(', ')} onChange={(e) => patch(i, { statuses: parseList(e.target.value) })} /></Field>
          )}
        </div>
      ))}
      <div className="cl-badge">
        <Check checked={draft.tags.resolution} onChange={(v) => setDraft({ ...draft, tags: { ...draft.tags, resolution: v } })}>Resolution tags (1080p, 4K)</Check>
        <Check checked={draft.tags.hdr} onChange={(v) => setDraft({ ...draft, tags: { ...draft.tags, hdr: v } })}>HDR tags</Check>
        <Check checked={draft.tags.audio} onChange={(v) => setDraft({ ...draft, tags: { ...draft.tags, audio: v } })}>Audio tags</Check>
      </div>
    </Card>
  );
}

export default function Collections() {
  usePageTitle('Collections');
  const q = useAdminCollections();
  const badges = useBadgeConfig();
  const del = useDeleteCollection();
  const order = useOrderCollections();
  const sync = useSyncTmdbCollections();
  const confirm = useConfirm();
  const [editing, setEditing] = useState<AdminCollection | 'new' | null>(null);

  const columns = (all: AdminCollection[]): Column<AdminCollection>[] => [
    { key: 'name', header: 'Collection', cell: (c) => <div className="ad-cell-stack"><strong>{c.name}</strong><span>{c.description ?? ''}</span></div> },
    { key: 'kind', header: 'Type', cell: (c) => <Pill>{c.kind}</Pill> },
    { key: 'count', header: 'Titles', cell: (c) => c.count },
    { key: 'home', header: 'On Home', cell: (c) => (c.pinned ? <Pill tone="accent">Pinned</Pill> : <span className="ad-muted">No</span>) },
    {
      key: 'actions',
      header: <span className="sr-only">Actions</span>,
      label: '',
      align: 'right',
      cell: (c) => {
        const ids = all.map((x) => x.id);
        return (
          <div className="cl-actions">
            <button type="button" className="btn btn-sm focusable" aria-label={`Move ${c.name} up`} onClick={() => order.mutate(shift(ids, c.id, -1))}>Up</button>
            <button type="button" className="btn btn-sm focusable" aria-label={`Move ${c.name} down`} onClick={() => order.mutate(shift(ids, c.id, 1))}>Down</button>
            <button type="button" className="btn btn-sm focusable" onClick={() => setEditing(c)}>Edit</button>
            <button
              type="button"
              className="btn btn-sm focusable"
              onClick={async () => {
                if (await confirm({ title: `Delete ${c.name}?`, body: 'The titles stay in your library.', confirmLabel: 'Delete', danger: true })) del.mutate(c.id);
              }}
            >
              Delete
            </button>
          </div>
        );
      },
    },
  ];

  return (
    <>
      <PageHeader
        title="Collections"
        subtitle="Smart, manual and TMDB collections. Pinned ones become rows on Home, in this order."
        actions={
          <>
            <button type="button" className="btn focusable" disabled={sync.isPending} onClick={() => sync.mutate()}>Sync TMDB collections</button>
            <button type="button" className="btn btn-primary focusable" onClick={() => setEditing('new')}>New collection</button>
          </>
        }
      />
      <Async q={q}>
        {({ collections }) => (
          <Card pad={false}>
            <DataTable columns={columns(collections)} rows={collections} rowKey={(c) => c.id} caption="Collections" empty={<Empty>No collections yet.</Empty>} />
          </Card>
        )}
      </Async>
      <Async q={badges}>{({ config, defaults }) => <BadgeEditor config={config} defaults={defaults} />}</Async>
      {editing && <Editor existing={editing === 'new' ? undefined : editing} onClose={() => setEditing(null)} />}
    </>
  );
}
