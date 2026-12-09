import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct } from '../api';
import { Card, Field, PageHeader, Pill, Toggle } from '../ui';

export interface PlexLibrary {
  sectionKey: string;
  title: string;
  kind: string;
  enabled: boolean;
  items: number;
}

export interface PlexServer {
  machineId: string;
  name: string;
  owner: string | null;
  owned: boolean;
  enabled: boolean;
  online: boolean | null;
  latencyMs: number | null;
  error: string | null;
  itemsImported: number;
  importError: string | null;
  importing: boolean;
  activeStreams: number;
  libraries: PlexLibrary[];
}

export interface PlexOverview {
  linked: boolean;
  username: string | null;
  options: { friendTitles: 'separate' | 'mixed' | 'hidden'; maxStreams: number; transcode: 'auto' | 'never' };
  servers: PlexServer[];
  activity: { machineId: string; server: string | null; seconds: number }[];
}

interface PinState {
  id: number;
  code: string;
  authUrl: string;
}

const KEY = ['admin', 'plex'];

export function serverStatus(s: PlexServer): { tone: 'ok' | 'bad' | 'muted'; text: string } {
  if (s.online === true) return { tone: 'ok', text: s.latencyMs != null ? `Online · ${s.latencyMs} ms` : 'Online' };
  if (s.online === false) return { tone: 'bad', text: s.error ? `Offline · ${s.error}` : 'Offline' };
  return { tone: 'muted', text: 'Not checked yet' };
}

export default function PlexFriends() {
  usePageTitle('Plex account');
  const q = useQuery({ queryKey: KEY, queryFn: ({ signal }) => api.get<PlexOverview>('/admin/plex', undefined, signal), refetchInterval: 10_000 });
  const [pin, setPin] = useState<PinState | null>(null);
  const [token, setToken] = useState('');
  const [msg, setMsg] = useState<string | null>(null);
  const o = q.data;

  useEffect(() => {
    if (!pin) return;
    const t = setInterval(() => {
      api.get<{ state: string }>(`/admin/plex/pin/${pin.id}`).then(
        (r) => {
          if (r.state !== 'pending') {
            setPin(null);
            setMsg(r.state === 'linked' ? null : 'The code expired. Start again.');
            void q.refetch();
          }
        },
        (e) => setMsg(errorMessage(e)),
      );
    }, 2500);
    return () => clearInterval(t);
  }, [pin, q]);

  const startPin = useAct(() => api.post<PinState>('/admin/plex/pin'), [], undefined);
  const linkToken = useAct((t: string) => api.put('/admin/plex/token', { token: t }), [KEY], 'Plex account linked.');
  const unlink = useAct(() => api.del('/admin/plex/account'), [KEY], 'Plex account unlinked.');
  const refresh = useAct(() => api.post('/admin/plex/refresh'), [KEY], 'Server list refreshed.');
  const options = useAct((b: Record<string, unknown>) => api.put('/admin/plex/options', b), [KEY], 'Saved.');
  const setServer = useAct((v: { id: string; enabled: boolean }) => api.put(`/admin/plex/servers/${v.id}`, { enabled: v.enabled }), [KEY]);
  const setLib = useAct((v: { id: string; key: string; enabled: boolean }) => api.put(`/admin/plex/servers/${v.id}/libraries/${v.key}`, { enabled: v.enabled }), [KEY]);
  const runImport = useAct((id: string) => api.post(`/admin/plex/servers/${id}/import`), [KEY], 'Import started.');

  const friends = (o?.servers ?? []).filter((s) => !s.owned);
  return (
    <>
      <PageHeader title="Plex account" subtitle="Play from the Plex servers friends have shared with you. Tachyon identifies itself as Tachyon, never as a Plex app, and goes easy on their servers: small pages, a pause between requests, a full rescan at most once a day." />
      <Card title="Account">
        {o?.linked ? (
          <div className="ad-form-actions">
            <Pill tone="ok">Linked as {o.username || 'your Plex account'}</Pill>
            <button type="button" className="btn focusable" onClick={() => refresh.mutate(undefined)}>Refresh servers</button>
            <button type="button" className="btn focusable" onClick={() => unlink.mutate(undefined)}>Unlink</button>
          </div>
        ) : (
          <div className="ad-form">
            {pin ? (
              <p>
                Open <a href={pin.authUrl} target="_blank" rel="noreferrer">the Plex sign-in page</a> and approve Tachyon. Code: <strong>{pin.code}</strong>. Waiting for you...
              </p>
            ) : (
              <div className="ad-form-actions">
                <button type="button" className="btn btn-primary focusable" disabled={startPin.isPending} onClick={() => startPin.mutate(undefined, { onSuccess: (p) => { setMsg(null); setPin(p); window.open(p.authUrl, '_blank', 'noreferrer'); } })}>
                  Sign in with Plex
                </button>
              </div>
            )}
            <Field label="Or paste an existing Plex token" hint="Stored on this server and never shown again.">
              <input className="ad-input" type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} />
            </Field>
            <div className="ad-form-actions">
              <button type="button" className="btn focusable" disabled={!token || linkToken.isPending} onClick={() => linkToken.mutate(token, { onSuccess: () => setToken('') })}>Link with token</button>
            </div>
            {msg && <Pill tone="bad">{msg}</Pill>}
          </div>
        )}
      </Card>
      {o?.linked && (
        <>
          <Card title="Options">
            <div className="ad-form">
              <Field label="Titles only a friend has">
                <select className="ad-input" value={o.options.friendTitles} onChange={(e) => options.mutate({ friendTitles: e.target.value })}>
                  <option value="separate">Show in a separate "From friends" library</option>
                  <option value="mixed">Mix into my libraries</option>
                  <option value="hidden">Don't show; only add friends' copies to titles I have</option>
                </select>
              </Field>
              <Field label="Most streams at once from one friend's server">
                <input className="ad-input" type="number" min={1} max={20} defaultValue={o.options.maxStreams} onBlur={(e) => { const n = Number(e.target.value); if (n >= 1 && n <= 20 && n !== o.options.maxStreams) options.mutate({ maxStreams: n }); }} />
              </Field>
              <Toggle checked={o.options.transcode === 'auto'} onChange={(v) => options.mutate({ transcode: v ? 'auto' : 'never' })} label="Let the friend's server convert files my device can't play" description="Off: Tachyon reads the whole file and converts it here, using more of your bandwidth." />
            </div>
          </Card>
          <Card title="Friends' servers">
            {friends.length === 0 && <p>No server is shared with this account.</p>}
            {friends.map((s) => {
              const st = serverStatus(s);
              return (
                <div key={s.machineId} className="ad-form">
                  <Toggle checked={s.enabled} onChange={(v) => setServer.mutate({ id: s.machineId, enabled: v })} label={s.name} description={s.owner ? `Shared by ${s.owner}` : undefined} />
                  <div className="ad-form-actions">
                    <Pill tone={st.tone}>{st.text}</Pill>
                    <Pill tone="muted">{s.itemsImported} items imported</Pill>
                    {s.activeStreams > 0 && <Pill tone="ok">Streaming now: {s.activeStreams}</Pill>}
                    {s.importError && <Pill tone="bad">{s.importError}</Pill>}
                  </div>
                  {s.enabled && (
                    <>
                      {s.libraries.map((l) => (
                        <label key={l.sectionKey} className="ad-check">
                          <input type="checkbox" checked={l.enabled} onChange={(e) => setLib.mutate({ id: s.machineId, key: l.sectionKey, enabled: e.target.checked })} /> {l.title} ({l.kind}, {l.items} imported)
                        </label>
                      ))}
                      <div className="ad-form-actions">
                        <button type="button" className="btn focusable" disabled={s.importing} onClick={() => runImport.mutate(s.machineId)}>{s.importing ? 'Importing...' : 'Import now'}</button>
                      </div>
                    </>
                  )}
                </div>
              );
            })}
          </Card>
        </>
      )}
    </>
  );
}
