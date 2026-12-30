import { useState, type FormEvent } from 'react';
import '../config.css';
import { Link } from 'react-router-dom';
import { authFetch } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { fmtBytes } from '../../lib/format';
import { errorMessage, useBackUpConfigNow, useConfigBackups, useRestoreConfigBackup, useSaveSettings, useSettings, useSettingsHistory, useUndoSetting } from '../api';
import { RestartBanner, SavePrompt } from '../RestartPrompt';
import { bySection, changeText, FILE_ONLY } from '../serverSettings';
import { useToast } from '../toast';
import type { ConfigEntry, SaveResult, SettingItem, SettingsResponse } from '../types';
import { Async, Card, DataTable, Field, PageHeader, Pill, useConfirm, type Column } from '../ui';
import { changedValues, Input, settingError } from './Settings';

type Draft = Record<string, string | boolean>;

const when = (iso: string) => new Date(iso).toLocaleString();

function History() {
  const q = useSettingsHistory();
  const undo = useUndoSetting();
  const confirm = useConfirm();
  const cols: Column<NonNullable<typeof q.data>[number]>[] = [
    { key: 'at', header: 'When', cell: (c) => when(c.at) },
    { key: 'by', header: 'Who', cell: (c) => c.by },
    { key: 'what', header: 'Setting', cell: (c) => c.label || c.key },
    { key: 'change', header: 'Change', cell: (c) => <span className="ad-mono ad-wrap">{changeText(c)}</span> },
    {
      key: 'undo',
      header: '',
      cell: (c) =>
        c.canUndo ? (
          <button
            type="button"
            className="btn btn-sm focusable"
            disabled={undo.isPending}
            aria-label={`Undo the change to ${c.label || c.key}`}
            onClick={async () => {
              if (await confirm({ title: 'Undo this change?', body: `${c.label || c.key} goes back to what it was before this change (${changeText(c)}).`, confirmLabel: 'Undo' })) undo.mutate(c.id);
            }}
          >
            Undo
          </button>
        ) : (
          c.secret && <span className="ad-hint">Enter a new one to change it</span>
        ),
    },
  ];
  return (
    <Card title="Change history" pad={false}>
      <p className="ad-note ad-note-in">Who changed what, newest first. Undo puts a setting back to what it was before that change; the undo is itself a change in this list. Keys and passwords are recorded as changed, never with their value.</p>
      <Async q={q}>{(rows) => <DataTable columns={cols} rows={rows} rowKey={(c) => String(c.id)} caption="Settings changes" empty="Nothing has been changed here yet." />}</Async>
    </Card>
  );
}

function Backups({ data, draftNode }: { data: SettingsResponse; draftNode: React.ReactNode }) {
  const q = useConfigBackups();
  const now = useBackUpConfigNow();
  const restore = useRestoreConfigBackup();
  const confirm = useConfirm();
  const toast = useToast();
  const file = data.configFile;
  const download = async (name: string) => {
    try {
      const res = await authFetch(`/admin/settings/backups/${encodeURIComponent(name)}`);
      if (!res.ok) throw new Error('The backup could not be downloaded.');
      const url = URL.createObjectURL(await res.blob());
      const a = document.createElement('a');
      a.href = url;
      a.download = `${name}.txt`;
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };
  const cols: Column<NonNullable<typeof q.data>[number]>[] = [
    { key: 'name', header: 'Backup', cell: (b) => <span className="ad-mono ad-wrap">{b.name}</span> },
    { key: 'at', header: 'Made', cell: (b) => when(b.at) },
    { key: 'size', header: 'Size', cell: (b) => fmtBytes(b.bytes) },
    {
      key: 'acts',
      header: '',
      cell: (b) => (
        <span className="ad-row-actions">
          <button type="button" className="btn btn-sm focusable" onClick={() => void download(b.name)} aria-label={`Download ${b.name}`}>Download</button>
          <button
            type="button"
            className="btn btn-sm focusable"
            disabled={restore.isPending}
            aria-label={`Restore ${b.name}`}
            onClick={async () => {
              if (await confirm({ title: 'Restore this backup?', body: `${file?.name ?? 'tachyon.toml'} goes back to how it was at ${when(b.at)} and the settings in it are applied. The current file is backed up first.`, confirmLabel: 'Restore' })) restore.mutate(b.name);
            }}
          >
            Restore
          </button>
        </span>
      ),
    },
  ];
  return (
    <Card title={`Backups of ${file?.name ?? 'tachyon.toml'}`} pad={false} actions={<button type="button" className="btn btn-sm focusable" disabled={now.isPending} onClick={() => now.mutate()}>Back up now</button>}>
      <div className="ad-form ad-pad">{draftNode}</div>
      <p className="ad-note ad-note-in">
        Before a change is written to the file, its previous version is copied into the {file?.backupFolder ?? 'tachyon-config-backups'} folder next to it, as often as you chose above. The newest copy is always kept. A copy holds what the file holds, secrets included, so the folder is as private as the file; a download hides keys, passwords and tokens.
      </p>
      <Async q={q}>{(rows) => <DataTable columns={cols} rows={rows} rowKey={(b) => b.name} caption="Backups of the config file" empty="No backups yet. One is made before the next change is written to the file." />}</Async>
    </Card>
  );
}

function FileOnly({ config }: { config: ConfigEntry[] }) {
  const value = (key: string) => config.find((c) => c.key === key)?.value;
  const show = (v: unknown) => (v === undefined || v === null ? '' : String(v));
  return (
    <Card title="Stays in tachyon.toml" pad={false} actions={<Pill tone="warn">Change in tachyon.toml</Pill>}>
      <p className="ad-note ad-note-in">These are needed before the database can be reached, so they cannot be changed here. Edit the file and restart. Secrets are not shown.</p>
      <ul className="ad-list ad-pad">
        {FILE_ONLY.map((f) => (
          <li key={f.key}>
            <span className="ad-mono">{f.key}</span> {show(value(f.key)) && <span className="ad-mono ad-wrap">= {show(value(f.key))}</span>} <span className="ad-hint">{f.note}</span>
          </li>
        ))}
        <li>
          <span className="ad-mono">[[sources]]</span> <span className="ad-hint">Sources have their own page: </span>
          <Link to="/admin/sources" className="ad-link">Sources</Link>
        </li>
        <li>
          <span className="ad-mono">[[tuners]]</span> <span className="ad-hint">Live TV tuners: </span>
          <Link to="/admin/livetv" className="ad-link">Live TV</Link>
        </li>
        <li>
          <span className="ad-mono">[[path_map]], [[plex_path_rules]], [nats], [ai]</span> <span className="ad-hint">Lists and tables with no page here; the AI page overrides [ai].</span>
        </li>
      </ul>
    </Card>
  );
}

export default function ServerSettings() {
  usePageTitle('Server settings');
  const q = useSettings();
  return (
    <>
      <PageHeader title="Server settings" subtitle="Everything in tachyon.toml you might want to tune, in one place. Saved in the database and written back to the file." />
      <Async q={q}>{(d) => <Body data={d} />}</Async>
    </>
  );
}

function Body({ data }: { data: SettingsResponse }) {
  const save = useSaveSettings();
  const [query, setQuery] = useState('');
  const [draft, setDraft] = useState<Draft>({});
  const [show, setShow] = useState(false);
  const [result, setResult] = useState<SaveResult | null>(null);
  const items = data.settings;
  const changed = changedValues(items, draft);
  const dirty = Object.keys(changed).length;
  const invalid = items.some((s) => draft[s.key] !== undefined && settingError(s, draft[s.key]));
  const sections = bySection(items.filter((s) => s.section !== 'configbackup'), query);
  const backupItems = items.filter((s) => s.section === 'configbackup');
  const searching = query.trim().length > 0;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setShow(true);
    if (invalid || !dirty) return;
    save.mutate(changed, { onSuccess: (r) => { setDraft({}); setShow(false); setResult(r); } });
  };
  const wants = (w: string) => !searching || w.includes(query.trim().toLowerCase());
  const input = (s: SettingItem) => <Input key={s.key} s={s} draft={draft} setDraft={setDraft} show={show} />;
  return (
    <form onSubmit={submit} noValidate className="ad-stack">
      <RestartBanner pending={data.restartPending ?? []} items={items} canRestart={Boolean(data.canRestart)} />
      {data.configFile && !data.configFile.writable && data.configFile.note && <div className="ad-callout ad-warn" role="status"><p>{data.configFile.note}</p></div>}
      {result && <SavePrompt result={result} items={items} canRestart={Boolean(data.canRestart)} onClose={() => setResult(null)} />}
      <Field label="Search all settings" hint="Words from a name or explanation, or the key as written in tachyon.toml.">
        <input className="field ad-input" type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="for example parallel, transcode, backup" spellCheck={false} />
      </Field>
      {sections.map((sec) => (
        <Card key={sec.id} title={sec.title} id={`section-${sec.id}`}>
          <p className="ad-note">{sec.about}</p>
          <div className="ad-form">{sec.items.map(input)}</div>
        </Card>
      ))}
      {!sections.length && !backupItems.some((s) => !searching || `${s.label} ${s.description}`.toLowerCase().includes(query.trim().toLowerCase())) && <p className="ad-muted" role="status">No setting matches &ldquo;{query}&rdquo;.</p>}
      {wants('requests') && (
        <Card title="Requests" actions={<Link to="/admin/requests" className="btn btn-sm focusable">Open</Link>}>
          <p className="ad-note">Request limits, approval and fulfilment are set on the Requests page. They are saved in the database there.</p>
        </Card>
      )}
      {(wants('ai') || wants('model') || wants('speech')) && (
        <Card title="AI" actions={<Link to="/admin/ai" className="btn btn-sm focusable">Open</Link>}>
          <p className="ad-note">Providers, models, keys and budgets are set on the AI page, which already overrides the [ai] table of tachyon.toml.</p>
        </Card>
      )}
      {!searching && <FileOnly config={data.config} />}
      <div className="ad-form-actions ad-sticky-actions">
        <button type="submit" className="btn btn-primary focusable" disabled={!dirty || save.isPending}>{save.isPending ? 'Saving…' : 'Save changes'}</button>
        <button type="button" className="btn focusable" disabled={!dirty} onClick={() => { setDraft({}); setShow(false); }}>Discard</button>
        {dirty > 0 && <span className="ad-hint" role="status">{dirty} unsaved {dirty === 1 ? 'change' : 'changes'}</span>}
      </div>
      {!searching && (
        <>
          <Backups data={data} draftNode={backupItems.map(input)} />
          <History />
        </>
      )}
    </form>
  );
}
