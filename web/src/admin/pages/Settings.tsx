import { useState, type FormEvent } from 'react';
import '../config.css';
import { Link } from 'react-router-dom';
import { usePageTitle } from '../../lib/usePageTitle';
import { useResetSetting, useSaveSettings, useSettings } from '../api';
import { validateNumber, validatePublicUrl } from '../validate';
import { Async, Card, DataTable, Field, PageHeader, Pill, Toggle, type Column } from '../ui';
import { settingAnchor } from '../search';
import { BackupsCard } from '../BackupsCard';
import { StorageCard } from '../StorageCard';
import type { ConfigEntry, SettingItem, SettingsResponse, SettingValue } from '../types';

type Draft = Record<string, string | boolean>;

const shown = (s: SettingItem, draft: Draft): string | boolean => draft[s.key] ?? (s.type === 'bool' ? Boolean(s.value) : s.value === null ? '' : String(s.value));

export function settingError(s: SettingItem, v: string | boolean): string | null {
  if (s.type === 'int' || s.type === 'number') {
    if (s.nullable && String(v).trim() === '') return null;
    return validateNumber(String(v), { min: s.min, max: s.max, int: s.type === 'int' });
  }
  if (s.key === 'public_url') return validatePublicUrl(String(v));
  if (s.type === 'string' && s.key === 'server_name' && !String(v).trim()) return 'Enter a name.';
  if (s.type === 'secret' && /\s/.test(String(v).trim())) return 'An API key has no spaces in it.';
  return null;
}

/** What to send for a changed field, typed as the server expects. */
export function toValue(s: SettingItem, v: string | boolean): SettingValue {
  if (s.type === 'bool') return Boolean(v);
  if (s.type === 'int' || s.type === 'number') return s.nullable && String(v).trim() === '' ? null : Number(v);
  return String(v).trim();
}

export function changedValues(items: SettingItem[], draft: Draft): Record<string, SettingValue> {
  const out: Record<string, SettingValue> = {};
  for (const s of items) {
    const d = draft[s.key];
    if (d === undefined) continue;
    const v = toValue(s, d);
    if (v !== s.value) out[s.key] = v;
  }
  return out;
}

/** A value as people read it: On/Off, "none" for empty ("automatic" for a number that may be left blank). */
export function showValue(v: SettingValue | null | undefined, nullable = false): string {
  if (v === null || v === undefined || v === '') return nullable ? 'automatic' : 'not set';
  if (typeof v === 'boolean') return v ? 'On' : 'Off';
  return String(v);
}

/** The line under a field: where its default comes from, and a way back to it once changed. */
function Default({ s }: { s: SettingItem }) {
  const reset = useResetSetting();
  const fromFile = s.fileValue !== undefined && s.fileValue !== null;
  return (
    <p className="ad-hint cf-default">
      {fromFile ? 'Config file' : 'Default'}: <span className="ad-mono">{showValue(s.default, s.nullable)}</span>
      {s.saved && (
        <button type="button" className="btn btn-sm focusable cf-reset" disabled={reset.isPending} onClick={() => reset.mutate(s.key)} aria-label={`Reset ${s.label} to ${fromFile ? 'the config file value' : 'its default'}`}>
          Reset
        </button>
      )}
    </p>
  );
}

/** Where a secret stands, without the secret. */
export function secretStatus(s: SettingItem): string {
  if (s.saved) return s.hint ? `Saved, ends ${s.hint}` : 'Saved';
  if (s.isSet) return 'Set in the config file';
  return 'Not set';
}

/** An API key: paste a new one to replace it; the saved one is never shown. */
function SecretInput({ s, draft, setDraft, show, badge }: { s: SettingItem; draft: Draft; setDraft: (f: (d: Draft) => Draft) => void; show: boolean; badge: React.ReactNode }) {
  const save = useSaveSettings();
  const v = String(draft[s.key] ?? '');
  const err = show ? settingError(s, v) : null;
  return (
    <div className="ad-setting" id={settingAnchor(s.key)}>
      <Field label={s.label} hint={s.description} error={err}>
        <input
          className="field ad-input ad-mono"
          type="password"
          value={v}
          onChange={(e) => setDraft((d) => ({ ...d, [s.key]: e.target.value }))}
          placeholder={s.isSet ? 'Paste a new key to replace it' : 'Paste the key'}
          autoComplete="off"
          spellCheck={false}
        />
      </Field>
      {badge}
      <p className="ad-hint cf-default">
        {secretStatus(s)}
        {s.saved && (
          <button type="button" className="btn btn-sm focusable cf-reset" disabled={save.isPending} onClick={() => save.mutate({ [s.key]: '' })} aria-label={`Remove the saved ${s.label}`}>
            Remove
          </button>
        )}
      </p>
    </div>
  );
}

function Input({ s, draft, setDraft, show }: { s: SettingItem; draft: Draft; setDraft: (f: (d: Draft) => Draft) => void; show: boolean }) {
  const v = shown(s, draft);
  const set = (x: string | boolean) => setDraft((d) => ({ ...d, [s.key]: x }));
  const badge = s.restart ? <Pill tone="warn" title="Takes effect the next time the server starts">Restart required</Pill> : null;
  if (s.type === 'secret') return <SecretInput s={s} draft={draft} setDraft={setDraft} show={show} badge={badge} />;
  if (s.type === 'bool') {
    return (
      <div className="ad-setting" id={settingAnchor(s.key)}>
        <Toggle checked={Boolean(v)} onChange={set} label={s.label} description={s.description} />
        {badge}
        <Default s={s} />
      </div>
    );
  }
  const err = show ? settingError(s, v) : null;
  return (
    <div className="ad-setting" id={settingAnchor(s.key)}>
      <Field label={s.label} hint={s.description} error={err}>
        {s.type === 'select' ? (
          <select className="field ad-input" value={String(v)} onChange={(e) => set(e.target.value)}>
            {s.options.map((o) => <option key={o} value={o}>{o}</option>)}
          </select>
        ) : (
          <input className="field ad-input" value={String(v)} onChange={(e) => set(e.target.value)} inputMode={s.type === 'string' ? undefined : 'decimal'} placeholder={s.nullable ? 'Automatic' : undefined} spellCheck={false} />
        )}
      </Field>
      {badge}
      <Default s={s} />
    </div>
  );
}

export function SettingsForm({ data, groups, title, children }: { data: SettingsResponse; groups: SettingItem['group'][]; title: string; children?: React.ReactNode }) {
  const save = useSaveSettings();
  const [draft, setDraft] = useState<Draft>({});
  const [show, setShow] = useState(false);
  const items = data.settings.filter((s) => groups.includes(s.group));
  const changed = changedValues(items, draft);
  const dirty = Object.keys(changed).length > 0;
  const invalid = items.some((s) => draft[s.key] !== undefined && settingError(s, draft[s.key]));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setShow(true);
    if (invalid || !dirty) return;
    save.mutate(changed, { onSuccess: () => { setDraft({}); setShow(false); } });
  };
  return (
    <Card title={title}>
      <form onSubmit={submit} noValidate className="ad-form">
        {items.map((s) => <Input key={s.key} s={s} draft={draft} setDraft={setDraft} show={show} />)}
        {children}
        <div className="ad-form-actions">
          <button type="submit" className="btn btn-primary focusable" disabled={!dirty || save.isPending}>{save.isPending ? 'Saving…' : 'Save changes'}</button>
          <button type="button" className="btn focusable" disabled={!dirty} onClick={() => { setDraft({}); setShow(false); }}>Discard</button>
          {dirty && <span className="ad-hint" role="status">{Object.keys(changed).length} unsaved {Object.keys(changed).length === 1 ? 'change' : 'changes'}</span>}
        </div>
      </form>
    </Card>
  );
}

function display(v: unknown): string {
  if (v === null || v === undefined) return 'not set';
  if (Array.isArray(v)) return v.join(', ') || 'none';
  return String(v);
}

export default function Settings() {
  usePageTitle('Settings');
  const q = useSettings();
  const editable = new Set(q.data?.settings.map((x) => x.key));
  const configCols: Column<ConfigEntry>[] = [
    { key: 'key', header: 'Setting', cell: (c) => <span className="ad-mono">{c.key}</span> },
    { key: 'value', header: 'Value', cell: (c) => <span className="ad-mono ad-wrap">{display(c.value)}</span> },
    { key: 'note', header: 'What it does', cell: (c) => c.note },
  ];
  return (
    <>
      <PageHeader title="Settings" subtitle="Server-wide options. Changes are saved to the catalog database." />
      <Async q={q}>
        {(d) => (
          <div className="ad-stack">
            <SettingsForm data={d} groups={['general']} title="General" />
            <SettingsForm data={d} groups={['library']} title="Library and metadata" />
            <SettingsForm data={d} groups={['keys']} title="Metadata keys" />
            <Card title="Remote access" actions={<Link to="/admin/remote" className="btn btn-sm focusable">Open</Link>}>
              <p className="ad-note">Public address: <span className="ad-mono">{d.remote.publicUrl || 'not set'}</span>. Reachability test, reverse proxy snippets, trusted proxies and the remote bitrate cap are on the Remote access page.</p>
            </Card>
            <StorageCard />
            <SettingsForm data={d} groups={['backups']} title="Backup settings" />
            <BackupsCard />
            <Card title="Config file" pad={false} actions={<Pill tone="warn">Restart required</Pill>}>
              <p className="ad-note ad-note-in">These can only be changed in the server&apos;s config file (the address it listens on, the database and secrets) and are read when it starts. Secrets are hidden. Everything else is editable on the pages above, with the config file&apos;s value as the default.</p>
              <DataTable columns={configCols} rows={d.config.filter((c) => !editable.has(c.key))} rowKey={(c) => c.key} caption="Config file settings" />
            </Card>
          </div>
        )}
      </Async>
    </>
  );
}
