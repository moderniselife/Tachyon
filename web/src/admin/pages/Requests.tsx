import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { statusLabel, useMyRequests } from '../../api/requests';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct } from '../api';
import { Async, Card, Field, PageHeader, Pill, Toggle } from '../ui';

interface Config {
  enabled: boolean;
  url: string;
  hasKey: boolean;
}

export default function Requests() {
  usePageTitle('Requests');
  const cfg = useQuery({ queryKey: ['admin', 'requests'], queryFn: ({ signal }) => api.get<Config>('/admin/requests/config', undefined, signal) });
  const all = useMyRequests('all');
  const [enabled, setEnabled] = useState(false);
  const [url, setUrl] = useState('');
  const [key, setKey] = useState('');
  const [test, setTest] = useState<{ ok: boolean; error?: string; version?: string } | null>(null);
  useEffect(() => {
    if (cfg.data) {
      setEnabled(cfg.data.enabled);
      setUrl(cfg.data.url);
    }
  }, [cfg.data]);
  const save = useAct((b: Record<string, unknown>) => api.put<Config>('/admin/requests/config', b), [['admin', 'requests'], ['requests']], 'Requests settings saved.');
  const body = () => ({ enabled, url, ...(key ? { apiKey: key } : {}) });
  return (
    <>
      <PageHeader title="Requests" subtitle="Let people request films and series that aren’t here yet, through Seerr (Overseerr and Jellyseerr work too). Requests go to Seerr, which hands them to Radarr and Sonarr." />
      <Card title="Seerr">
        <form
          className="ad-form"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate(body(), { onSuccess: () => setKey('') });
          }}
        >
          <Toggle checked={enabled} onChange={setEnabled} label="Allow requests" description="Profiles with a rating limit can’t request." />
          <Field label="Seerr address" hint="For example http://192.168.1.124:5055">
            <input className="ad-input" type="url" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="http://host:5055" />
          </Field>
          <Field label="API key" hint={cfg.data?.hasKey ? 'A key is saved. Leave blank to keep it.' : 'Seerr → Settings → General → API Key'}>
            <input className="ad-input" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} />
          </Field>
          <div className="ad-form-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={save.isPending}>Save</button>
            <button
              type="button"
              className="btn focusable"
              onClick={() => {
                setTest(null);
                api.post<{ ok: boolean; error?: string; version?: string }>('/admin/requests/test', body()).then(setTest, (e) => setTest({ ok: false, error: errorMessage(e) }));
              }}
            >
              Test connection
            </button>
            {test && (test.ok ? <Pill tone="ok">Connected{test.version ? ` · Seerr ${test.version}` : ''}</Pill> : <Pill tone="bad">{test.error ?? 'Failed'}</Pill>)}
          </div>
        </form>
      </Card>
      <Card title="All requests">
        <Async q={all}>
          {(d) =>
            d.items.length === 0 ? (
              <p className="ad-muted">No requests yet.</p>
            ) : (
              <div className="ad-table-wrap"><table className="ad-table">
                <thead><tr><th>Title</th><th>Who</th><th>When</th><th>Status</th></tr></thead>
                <tbody>
                  {d.items.map((r) => (
                    <tr key={r.id}>
                      <td>{r.title}{r.year ? ` (${r.year})` : ''} <span className="ad-muted">{r.mediaType === 'tv' ? 'Series' : 'Film'}</span></td>
                      <td>{r.user}</td>
                      <td>{new Date(r.createdAt).toLocaleDateString()}</td>
                      <td><Pill tone={r.status === 'available' ? 'ok' : r.status === 'declined' || r.status === 'failed' ? 'bad' : 'muted'}>{statusLabel[r.status] ?? r.status}</Pill></td>
                    </tr>
                  ))}
                </tbody>
              </table></div>
            )
          }
        </Async>
      </Card>
    </>
  );
}
