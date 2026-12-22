import { useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct } from '../api';
import { useToast } from '../toast';
import { Async, Card, Empty, Field, Modal, PageHeader, Pill, Toggle, useConfirm } from '../ui';

type Kind = 'public' | 'semi-private' | 'private';

export interface Setting {
  name: string;
  type: string;
  label: string;
  value: unknown;
  options?: Record<string, string>;
  secret: boolean;
}

export interface Indexer {
  id: string;
  definition: string;
  name: string;
  type: Kind | null;
  enabled: boolean;
  url: string;
  links: string[];
  settings: Setting[];
  state: 'ok' | 'untested' | 'failing' | 'resting' | 'off' | 'gone';
  error: string | null;
  lastOk: number | null;
  lastResults: number | null;
  retryAt: number | null;
}

interface Available {
  id: string;
  name: string;
  description: string;
  type: Kind;
  language: string;
  links: string[];
  settings: Setting[];
  note: string | null;
}

interface Listing {
  configured: boolean;
  searched?: boolean;
  localTorrents?: boolean;
  indexers?: Indexer[];
  problems?: string[];
  prowlarr?: boolean;
}

interface Imported { added: string[]; needsLogin: string[]; already: string[]; notAvailable: string[] }

const KEY = ['admin', 'indexers'];
const KEYS = [KEY, ['admin', 'search-health']];
const KIND: Record<Kind, string> = { public: 'Public', 'semi-private': 'Semi-private', private: 'Private' };
const STATE: Record<Indexer['state'], { text: string; tone: 'ok' | 'bad' | 'muted' }> = {
  ok: { text: 'Working', tone: 'ok' },
  untested: { text: 'Not tried yet', tone: 'muted' },
  failing: { text: 'Failing', tone: 'bad' },
  resting: { text: 'Failing', tone: 'bad' },
  off: { text: 'Off', tone: 'muted' },
  gone: { text: 'Gone', tone: 'bad' },
};

/** The line under an indexer's name. */
export function describe(i: Pick<Indexer, 'enabled' | 'error' | 'lastOk' | 'retryAt' | 'url'>, now: number): string {
  const at = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  if (!i.enabled) return i.url;
  if (i.error) return `${i.error.replace(/\.$/, '')}.${i.retryAt && i.retryAt > now ? ` Trying again at ${at(i.retryAt)}.` : ''}`;
  return i.lastOk ? `Last searched ${new Date(i.lastOk).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })}` : i.url;
}

/** What came over from Prowlarr, in a few sentences. */
export function imported(i: Imported): string {
  const said = [i.added.length ? `Added ${i.added.join(', ')}.` : ''];
  if (i.needsLogin.length) said.push(`Prowlarr doesn’t give passwords out, so ${i.needsLogin.join(', ')} ${i.needsLogin.length === 1 ? 'is' : 'are'} off until you type the login in.`);
  if (i.notAvailable.length) said.push(`Not available here: ${i.notAvailable.join(', ')}.`);
  return said.filter(Boolean).join(' ') || 'Nothing new to bring over.';
}

export default function Indexers() {
  usePageTitle('Indexers');
  const q = useQuery({ queryKey: KEY, queryFn: ({ signal }) => api.get<Listing>('/admin/indexers', undefined, signal), refetchInterval: 15_000 });
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<Indexer | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const confirm = useConfirm();
  const toast = useToast();
  const toggle = useAct(({ id, enabled }: { id: string; enabled: boolean }) => api.put<Indexer>(`/admin/indexers/${id}`, { enabled }), KEYS);
  const remove = useAct((i: Indexer) => api.del(`/admin/indexers/${i.id}`), KEYS, (_, i) => `Removed ${i.name}.`);
  const test = useAct(async (i: Indexer) => {
    const r = await api.post<{ results: number; error: string | null }>(`/admin/indexers/${i.id}/test`);
    if (r.error) toast.error(r.error);
    else toast.success(`${i.name} works: ${r.results} releases.`);
  }, KEYS);
  const bring = useAct(() => api.post<Imported>('/admin/indexers/import'), KEYS);
  const busy = (i: Indexer) => test.isPending && test.variables?.id === i.id;

  return (
    <>
      <PageHeader
        title="Indexers"
        subtitle="Tracker sites SchroDrive searches itself for requests, without Prowlarr or Jackett."
        actions={q.data?.configured && (
          <>
            {q.data.prowlarr && <button type="button" className="btn focusable" disabled={bring.isPending} onClick={() => bring.mutate(undefined, { onSuccess: (r) => setResult(imported(r)) })}>{bring.isPending ? 'Bringing them over…' : 'Bring over from Prowlarr'}</button>}
            <button type="button" className="btn btn-primary focusable" onClick={() => setAdding(true)}>Add an indexer</button>
          </>
        )}
      />
      <Async q={q}>
        {(d) => {
          if (!d.configured) return <Empty action={<Link to="/admin/requests" className="btn focusable">Set up requests</Link>}>Set SchroDrive as the indexer or download client under Requests to use its indexers.</Empty>;
          const list = d.indexers ?? [];
          const others = (d.problems ?? []).filter((p) => p.startsWith('Prowlarr'));
          const needsLocal = !d.localTorrents && list.some((i) => i.type === 'private' && i.enabled);
          return (
            <>
              {result && <Notice title="From Prowlarr" onClose={() => setResult(null)}>{result}</Notice>}
              {!d.searched && <Notice title="Requests don’t search these yet">Choose SchroDrive as the indexer on the <Link to="/admin/requests">Requests</Link> page.</Notice>}
              {needsLocal && <Notice title="Private trackers can’t download yet">Their torrents never go to a debrid service, so SchroDrive downloads them itself. Set LOCAL_TORRENTS_ENABLED=true in SchroDrive and restart it.</Notice>}
              <Card title="Your indexers">
                {list.length === 0 ? <p className="ad-muted">None yet. Add a few public ones, and any private trackers you belong to.</p> : (
                  <ul className="ad-token-list">
                    {list.map((i) => (
                      <li key={i.id} className="ad-token-row tor-row">
                        <div className="tor-what">
                          <strong className="tor-name">{i.name}</strong> {i.type && i.type !== 'public' && <Pill>{KIND[i.type]}</Pill>} <Pill tone={STATE[i.state].tone}>{STATE[i.state].text}</Pill>
                          <div className="ad-muted ad-small">{describe(i, Date.now())}</div>
                        </div>
                        <span className="ad-inline">
                          {i.state !== 'gone' && (
                            <>
                              <button type="button" className="btn btn-sm focusable" aria-label={`Turn ${i.name} ${i.enabled ? 'off' : 'on'}`} disabled={toggle.isPending} onClick={() => toggle.mutate({ id: i.id, enabled: !i.enabled })}>{i.enabled ? 'Turn off' : 'Turn on'}</button>
                              <button type="button" className="btn btn-sm focusable" aria-label={`Test ${i.name}`} disabled={test.isPending} onClick={() => test.mutate(i)}>{busy(i) ? 'Testing…' : 'Test'}</button>
                              <button type="button" className="btn btn-sm focusable" aria-label={`Set up ${i.name}`} onClick={() => setEditing(i)}>Set up</button>
                            </>
                          )}
                          <button type="button" className="btn btn-sm focusable" aria-label={`Remove ${i.name}`} onClick={() => void confirm({ title: `Remove ${i.name}?`, body: 'Its login is deleted too.', confirmLabel: 'Remove', danger: true }).then((yes) => { if (yes) remove.mutate(i); })}>Remove</button>
                        </span>
                      </li>
                    ))}
                  </ul>
                )}
              </Card>
              {others.length > 0 && (
                <Card title="Prowlarr">
                  <p className="ad-muted">SchroDrive also searches your Prowlarr, which says:</p>
                  <ul className="ad-token-list">{others.map((p) => <li key={p} className="ad-token-row">{p.replace(/^Prowlarr: /, '')}</li>)}</ul>
                </Card>
              )}
            </>
          );
        }}
      </Async>
      {adding && <Add have={new Set((q.data?.indexers ?? []).map((i) => i.definition))} onClose={() => setAdding(false)} />}
      {editing && (
        <SetUp
          title={editing.name}
          links={editing.links}
          url={editing.url}
          settings={editing.settings}
          action="Save and test"
          save={(b) => api.put<Indexer>(`/admin/indexers/${editing.id}`, b)}
          onClose={() => setEditing(null)}
        />
      )}
    </>
  );
}

function Notice({ title, children, onClose }: { title: string; children: React.ReactNode; onClose?: () => void }) {
  return (
    <section className="ad-update" aria-label={title} role="status">
      <div className="ad-update-head">
        <div>
          <strong>{title}</strong>
          <p className="ad-hint">{children}</p>
        </div>
        {onClose && <div className="ad-head-actions"><button type="button" className="btn btn-sm focusable" onClick={onClose}>Dismiss</button></div>}
      </div>
    </section>
  );
}

function Add({ have, onClose }: { have: Set<string>; onClose: () => void }) {
  const q = useQuery({ queryKey: [...KEY, 'available'], queryFn: ({ signal }) => api.get<{ available: Available[] }>('/admin/indexers/available', undefined, signal), staleTime: 3_600_000 });
  const [text, setText] = useState('');
  const [kind, setKind] = useState<Kind | ''>('public');
  const [chosen, setChosen] = useState<Available | null>(null);
  const shown = useMemo(() => {
    const t = text.trim().toLowerCase();
    return (q.data?.available ?? []).filter((a) => (!kind || a.type === kind) && (!t || `${a.name} ${a.description}`.toLowerCase().includes(t)));
  }, [q.data, text, kind]);
  if (chosen) {
    return (
      <SetUp
        title={chosen.name}
        note={chosen.note}
        links={chosen.links}
        url={chosen.links[0] ?? ''}
        settings={chosen.settings}
        action="Add"
        save={(b) => api.post<Indexer>('/admin/indexers', { definition: chosen.id, ...b })}
        added
        onClose={onClose}
      />
    );
  }
  return (
    <Modal title="Add an indexer" onClose={onClose} wide>
      <div className="ad-form">
        <Field label="Find a tracker"><input className="ad-input" type="search" value={text} onChange={(e) => setText(e.target.value)} /></Field>
        <Field label="Kind">
          <select className="ad-input" value={kind} onChange={(e) => setKind(e.target.value as Kind | '')}>
            {Object.entries(KIND).map(([k, l]) => <option key={k} value={k}>{l}</option>)}
            <option value="">All</option>
          </select>
        </Field>
      </div>
      <Async q={q}>
        {() => (shown.length === 0 ? <p className="ad-muted">No tracker matches.</p> : (
          <ul className="ad-token-list ix-list">
            {shown.map((a) => (
              <li key={a.id} className="ad-token-row tor-row">
                <div className="tor-what">
                  <strong>{a.name}</strong> <Pill>{a.language}</Pill> {have.has(a.id) && <Pill tone="ok">Added</Pill>}
                  <div className="ad-muted ad-small">{a.description}</div>
                  {a.note && <div className="ad-warn ad-small">{a.note}</div>}
                </div>
                <button type="button" className="btn btn-sm focusable" aria-label={`Add ${a.name}`} onClick={() => setChosen(a)}>Add</button>
              </li>
            ))}
          </ul>
        ))}
      </Async>
    </Modal>
  );
}

interface Body { url: string; settings: Record<string, unknown> }

function SetUp({ title, note, links, url, settings, action, save, added = false, onClose }: {
  title: string;
  note?: string | null;
  links: string[];
  url: string;
  settings: Setting[];
  action: string;
  save: (b: Body) => Promise<Indexer>;
  /** It is new, so it is on the list even when trying it fails. */
  added?: boolean;
  onClose: () => void;
}) {
  const [site, setSite] = useState(url);
  const [v, setV] = useState<Record<string, unknown>>(() => Object.fromEntries(settings.map((s) => [s.name, s.value])));
  const [failed, setFailed] = useState<string | null>(null);
  const toast = useToast();
  const go = useAct(save, KEYS);
  const set = (name: string, value: unknown) => setV((o) => ({ ...o, [name]: value }));
  const done = () => {
    setFailed(null);
    go.mutate({ url: site.trim(), settings: v }, {
      onSuccess: (i) => {
        if (!i.error) toast.success(`${title} works: ${i.lastResults ?? 0} releases.`);
        else if (added) toast.error(`${title} was added but isn’t working. ${i.error}`);
        else { setFailed(i.error); return; }
        onClose();
      },
      onError: (e) => setFailed(errorMessage(e)),
    });
  };
  return (
    <Modal
      title={title}
      onClose={onClose}
      onSubmit={(e) => { e.preventDefault(); done(); }}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button type="submit" className="btn btn-primary focusable" disabled={go.isPending}>{go.isPending ? 'Trying it…' : action}</button>
        </>
      }
    >
      <div className="ad-form">
        {note && <p className="ad-warn">{note}</p>}
        <Field label="Site address">
          <input className="ad-input" type="url" list="ix-links" value={site} onChange={(e) => setSite(e.target.value)} />
        </Field>
        <datalist id="ix-links">{links.map((l) => <option key={l} value={l} />)}</datalist>
        {settings.map((s) => {
          if (s.type === 'checkbox') return <Toggle key={s.name} checked={v[s.name] === true || v[s.name] === 'true'} onChange={(on) => set(s.name, on)} label={s.label} />;
          return (
            <Field key={s.name} label={s.label}>
              {s.type === 'select' && s.options ? (
                <select className="ad-input" value={String(v[s.name] ?? '')} onChange={(e) => set(s.name, e.target.value)}>
                  {Object.entries(s.options).map(([k, l]) => <option key={k} value={k}>{l}</option>)}
                </select>
              ) : (
                <input className="ad-input" type={s.secret ? 'password' : 'text'} autoComplete="off" value={String(v[s.name] ?? '')} onFocus={(e) => s.secret && e.target.select()} onChange={(e) => set(s.name, e.target.value)} />
              )}
            </Field>
          );
        })}
        {failed && <p className="ad-err" role="alert">{failed}</p>}
      </div>
    </Modal>
  );
}
