import { useState } from 'react';
import { api } from '../../api/client';
import { errorMessage } from '../api';
import { Check, Field, Modal, Pill, Toggle } from '../ui';

export interface PrivateTracker {
  id: string;
  name: string;
  kind: string;
  url: string;
  hasKey: boolean;
  enabled: boolean;
  always: boolean;
  ratio: number | null;
  hours: number | null;
  both: boolean;
  keepRatio: number | null;
  /** Typed here and not saved yet. */
  apiKey?: string;
}

const KIND: Record<string, { label: string; url: string; key: string }> = {
  torznab: {
    label: 'Torznab feed (Prowlarr, Jackett or the site’s own)',
    url: 'In Prowlarr: its address, the tracker’s number and /api, like http://host:9696/3/api. In Jackett: “Copy Torznab Feed”.',
    key: 'Prowlarr’s or Jackett’s API key, or the site’s.',
  },
  unit3d: { label: 'UNIT3D site', url: 'The site’s address, like https://tracker.example.org', key: 'On the site: your profile → Settings → API Token.' },
  gazelle: { label: 'Gazelle music site (Redacted, Orpheus)', url: 'The site’s address, like https://tracker.example.org', key: 'On the site: your settings → API keys. It needs the Torrents permission.' },
};

export const NEW_TRACKER: PrivateTracker = { id: '', name: '', kind: 'torznab', url: '', hasKey: false, enabled: true, always: false, ratio: null, hours: null, both: false, keepRatio: null };

/** What the tracker asks for, in a few words. */
export function asks(t: Pick<PrivateTracker, 'ratio' | 'hours' | 'both'>): string {
  const parts = [t.ratio ? `ratio ${t.ratio}` : '', t.hours ? `${t.hours} hours` : ''].filter(Boolean);
  return parts.length ? `seeds to ${parts.join(t.both ? ' and ' : ' or ')}` : 'seeds for as long as SchroDrive is set to';
}

const num = (s: string) => (s.trim() === '' || !Number.isFinite(Number(s)) || Number(s) <= 0 ? null : Number(s));

/** The private trackers searched for requests. Changes are saved with the rest of the page. */
export default function PrivateTrackers({ value, onChange }: { value: PrivateTracker[]; onChange: (t: PrivateTracker[]) => void }) {
  const [editing, setEditing] = useState<number | null>(null);
  const [results, setResults] = useState<Record<number, { ok: boolean; text: string }>>({});
  const put = (i: number, t: PrivateTracker) => {
    onChange(i < value.length ? value.map((v, n) => (n === i ? t : v)) : [...value, t]);
    setResults({});
  };
  const test = async (i: number) => {
    setResults((r) => ({ ...r, [i]: { ok: true, text: 'Testing…' } }));
    const got = await api
      .post<{ ok: boolean; error?: string; results?: number }>('/admin/requests/test', { target: 'tracker', tracker: i, trackers: value })
      .then((r) => ({ ok: r.ok, text: r.ok ? `Answered · ${r.results ?? 0} results for a test search` : (r.error ?? 'Failed') }), (e: unknown) => ({ ok: false, text: errorMessage(e) }));
    setResults((r) => ({ ...r, [i]: got }));
  };
  return (
    <>
      <p className="ad-muted">
        Searched along with the indexer. Tachyon fetches the .torrent file itself and SchroDrive downloads and seeds it on its own disk, so it never goes to a debrid service. SchroDrive needs LOCAL_TORRENTS_ENABLED=true.
      </p>
      {value.length > 0 && (
        <ul className="ad-token-list">
          {value.map((t, i) => (
            <li key={t.id || `new-${i}`} className="ad-token-row">
              <div>
                <strong>{t.name}</strong> {!t.enabled && <Pill>Off</Pill>} {results[i] && <Pill tone={results[i].ok ? 'ok' : 'bad'}>{results[i].text}</Pill>}
                <div className="ad-muted ad-small">{t.always ? 'Used like any other source' : 'Used when nothing else fits'} · {asks(t)}</div>
              </div>
              <span className="ad-inline">
                <button type="button" className="btn btn-sm focusable" aria-label={`Test ${t.name}`} onClick={() => void test(i)}>Test</button>
                <button type="button" className="btn btn-sm focusable" aria-label={`Edit ${t.name}`} onClick={() => setEditing(i)}>Edit</button>
                <button type="button" className="btn btn-sm focusable" aria-label={`Remove ${t.name}`} onClick={() => { onChange(value.filter((_, n) => n !== i)); setResults({}); }}>Remove</button>
              </span>
            </li>
          ))}
        </ul>
      )}
      <div className="ad-form-actions">
        <button type="button" className="btn focusable" onClick={() => setEditing(value.length)}>Add a private tracker</button>
      </div>
      {editing !== null && <Edit tracker={value[editing] ?? NEW_TRACKER} onClose={() => setEditing(null)} onSave={(t) => { put(editing, t); setEditing(null); }} />}
    </>
  );
}

function Edit({ tracker, onClose, onSave }: { tracker: PrivateTracker; onClose: () => void; onSave: (t: PrivateTracker) => void }) {
  const [t, setT] = useState(tracker);
  const [n, setN] = useState({ ratio: String(tracker.ratio ?? ''), hours: String(tracker.hours ?? ''), keep: String(tracker.keepRatio ?? '') });
  const kind = KIND[t.kind] ?? KIND.torznab;
  const ok = t.name.trim() !== '' && /^https?:\/\/./.test(t.url.trim());
  const done = () => ok && onSave({ ...t, name: t.name.trim(), url: t.url.trim(), ratio: num(n.ratio), hours: num(n.hours), keepRatio: num(n.keep) });
  return (
    <Modal
      side
      title={tracker.name || 'Add a private tracker'}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button type="button" className="btn btn-primary focusable" disabled={!ok} onClick={done}>Done</button>
        </>
      }
    >
      <div className="ad-form">
        <Field label="Name"><input className="ad-input" value={t.name} onChange={(e) => setT({ ...t, name: e.target.value })} /></Field>
        <Field label="Type">
          <select className="ad-input" value={t.kind} onChange={(e) => setT({ ...t, kind: e.target.value })}>
            {Object.entries(KIND).map(([k, v]) => <option key={k} value={k}>{v.label}</option>)}
          </select>
        </Field>
        <Field label="Address" hint={kind.url}><input className="ad-input" type="url" value={t.url} onChange={(e) => setT({ ...t, url: e.target.value })} /></Field>
        <Field label="API key" hint={t.hasKey ? 'A key is saved. Leave blank to keep it.' : kind.key}>
          <input className="ad-input" type="password" autoComplete="off" value={t.apiKey ?? ''} onChange={(e) => setT({ ...t, apiKey: e.target.value })} />
        </Field>
        <Toggle checked={t.enabled} onChange={(v) => setT({ ...t, enabled: v })} label="Search it" />
        <Toggle checked={t.always} onChange={(v) => setT({ ...t, always: v })} label="Use it like any other source" description="Off: only when nothing else fits, as each download costs ratio and disk space." />
        <h3 className="ad-subhead">What it asks for</h3>
        <p className="ad-muted">From the tracker’s rules. SchroDrive seeds every torrent until this is met. Left empty, what the feed says is used.</p>
        <Field label="Ratio for each torrent"><input className="ad-input" inputMode="decimal" value={n.ratio} onChange={(e) => setN({ ...n, ratio: e.target.value })} placeholder="None" /></Field>
        <Field label="Hours to seed each torrent"><input className="ad-input" inputMode="decimal" value={n.hours} onChange={(e) => setN({ ...n, hours: e.target.value })} placeholder="None" /></Field>
        <Check checked={t.both} onChange={(v) => setT({ ...t, both: v })}>Both are needed (otherwise either is enough)</Check>
        <Field label="Overall ratio to stay above" hint="Below it, SchroDrive seeds everything from this tracker again.">
          <input className="ad-input" inputMode="decimal" value={n.keep} onChange={(e) => setN({ ...n, keep: e.target.value })} placeholder="None" />
        </Field>
      </div>
    </Modal>
  );
}
