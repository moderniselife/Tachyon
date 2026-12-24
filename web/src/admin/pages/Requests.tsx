import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { requestParts, skippable, statusLabel, useMyRequests, type MediaRequest } from '../../api/requests';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct } from '../api';
import { Async, Card, Field, PageHeader, Pill, Toggle, TableWrap } from '../ui';
import SearchBanner from '../SearchBanner';
import PrivateTrackers, { type PrivateTracker } from './PrivateTrackers';
import ReleasePicker from './ReleasePicker';
import { RequestProgress } from '../../components/RequestProgress';

interface Quality {
  resolution: number;
  maxMovieGb: number;
  maxEpisodeGb: number;
  /** Missing from servers older than this page. */
  minSeeders?: number;
  exclude: string[];
}

export interface RequestsConfig {
  enabled: boolean;
  mode: 'native' | 'seerr';
  url: string;
  hasKey: boolean;
  autoApprove: boolean;
  autoApproveAdmins: boolean;
  perAccount: boolean;
  movieQuota: { limit: number; days: number };
  seriesQuota: { limit: number; days: number };
  indexer: { kind: string; url: string; hasKey: boolean };
  client: { kind: string; url: string; username: string; hasPassword: boolean; category: string; /** Missing from older servers. */ fallback?: boolean };
  quality: Quality;
  /** Missing from servers older than this page. */
  trackers?: PrivateTracker[];
}

type TestResult = { ok: boolean; error?: string; version?: string; results?: number } | null;

const numberOr = (s: string, d: number) => {
  const n = Number(s);
  return s.trim() === '' || !Number.isFinite(n) || n < 0 ? d : n;
};

function TestButton({ label, body, describe }: { label: string; body: () => Record<string, unknown>; describe: (r: NonNullable<TestResult>) => string }) {
  const [res, setRes] = useState<TestResult>(null);
  const [busy, setBusy] = useState(false);
  return (
    <>
      <button
        type="button"
        className="btn focusable"
        disabled={busy}
        onClick={() => {
          setRes(null);
          setBusy(true);
          api
            .post<NonNullable<TestResult>>('/admin/requests/test', body())
            .then(setRes, (e) => setRes({ ok: false, error: errorMessage(e) }))
            .finally(() => setBusy(false));
        }}
      >
        {busy ? 'Testing…' : label}
      </button>
      {res && (res.ok ? <Pill tone="ok">{describe(res)}</Pill> : <Pill tone="bad">{res.error ?? 'Failed'}</Pill>)}
    </>
  );
}

const tone = (s: MediaRequest['status']) => (s === 'available' ? 'ok' : s === 'declined' || s === 'failed' ? 'bad' : s === 'pending' ? 'warn' : 'muted');

/** The queue's filters, by what an admin would do about them. */
const FILTERS: { label: string; is: (r: MediaRequest) => boolean }[] = [
  { label: 'All', is: () => true },
  { label: 'Waiting', is: (r) => r.status === 'pending' },
  { label: 'Failed', is: (r) => r.status === 'failed' },
  { label: 'Available', is: (r) => r.status === 'available' },
];

export default function Requests() {
  usePageTitle('Requests');
  const [filter, setFilter] = useState(FILTERS[0]);
  const cfg = useQuery({ queryKey: ['admin', 'requests'], queryFn: ({ signal }) => api.get<RequestsConfig>('/admin/requests/config', undefined, signal) });
  const all = useMyRequests('all');
  const [picking, setPicking] = useState<MediaRequest | null>(null);
  const [enabled, setEnabled] = useState(false);
  const [mode, setMode] = useState<'native' | 'seerr'>('native');
  const [url, setUrl] = useState('');
  const [key, setKey] = useState('');
  const [auto, setAuto] = useState(false);
  const [autoAdmin, setAutoAdmin] = useState(true);
  const [perAccount, setPerAccount] = useState(false);
  const [mq, setMq] = useState({ limit: '', days: '' });
  const [sq, setSq] = useState({ limit: '', days: '' });
  const [ix, setIx] = useState({ kind: 'schrodrive', url: '', apiKey: '' });
  const [cl, setCl] = useState({ kind: 'schrodrive', url: '', username: '', password: '', category: '', fallback: true });
  const [q, setQ] = useState({ resolution: '1080', maxMovieGb: '30', maxEpisodeGb: '6', minSeeders: '3', exclude: '' });
  const [trackers, setTrackers] = useState<PrivateTracker[]>([]);
  useEffect(() => {
    const d = cfg.data;
    if (!d) return;
    setEnabled(d.enabled);
    setMode(d.mode);
    setUrl(d.url);
    setAuto(d.autoApprove);
    setAutoAdmin(d.autoApproveAdmins);
    setPerAccount(d.perAccount ?? false);
    setMq({ limit: d.movieQuota.limit ? String(d.movieQuota.limit) : '', days: d.movieQuota.days ? String(d.movieQuota.days) : '' });
    setSq({ limit: d.seriesQuota.limit ? String(d.seriesQuota.limit) : '', days: d.seriesQuota.days ? String(d.seriesQuota.days) : '' });
    setIx({ kind: d.indexer.kind || 'schrodrive', url: d.indexer.url, apiKey: '' });
    setCl({ kind: d.client.kind || 'schrodrive', url: d.client.url, username: d.client.username, password: '', category: d.client.category, fallback: d.client.fallback ?? true });
    setQ({ resolution: String(d.quality.resolution), maxMovieGb: String(d.quality.maxMovieGb), maxEpisodeGb: String(d.quality.maxEpisodeGb), minSeeders: String(d.quality.minSeeders ?? 3), exclude: d.quality.exclude.join(', ') });
    setTrackers(d.trackers ?? []);
  }, [cfg.data]);
  const save = useAct((b: Record<string, unknown>) => api.put<RequestsConfig>('/admin/requests/config', b), [['admin', 'requests'], ['requests']], 'Requests settings saved.');
  const decide = useAct(({ id, action }: { id: string; action: 'approve' | 'decline' | 'retry' }) => api.post(`/admin/requests/${id}/${action}`, {}), [['requests']], 'Request updated.');
  const first = useAct((id: string) => api.post<{ message: string }>(`/requests/${id}/first`, {}), [['requests']], (v) => `${v.message}.`);
  const showIt = useAct((id: string) => api.post(`/admin/language-hiding/title/${id}/exempt`), [['requests'], ['admin', 'requests']], 'It is shown now. The request finishes by itself within a minute.');
  const body = () => ({
    enabled,
    mode,
    url,
    ...(key ? { apiKey: key } : {}),
    autoApprove: auto,
    autoApproveAdmins: autoAdmin,
    perAccount,
    movieQuota: { limit: numberOr(mq.limit, 0), days: mq.limit ? numberOr(mq.days, 7) : 0 },
    seriesQuota: { limit: numberOr(sq.limit, 0), days: sq.limit ? numberOr(sq.days, 7) : 0 },
    indexer: { kind: ix.kind, url: ix.url, ...(ix.apiKey ? { apiKey: ix.apiKey } : {}) },
    client: { kind: cl.kind, url: cl.url, username: cl.username, category: cl.category, fallback: cl.fallback, ...(cl.password ? { password: cl.password } : {}) },
    quality: {
      resolution: Number(q.resolution),
      maxMovieGb: numberOr(q.maxMovieGb, 30),
      maxEpisodeGb: numberOr(q.maxEpisodeGb, 6),
      minSeeders: Math.round(numberOr(q.minSeeders, 3)),
      exclude: q.exclude.split(',').map((s) => s.trim()).filter(Boolean),
    },
    trackers,
  });
  const native = mode === 'native';
  return (
    <>
      <PageHeader
        title="Requests"
        subtitle="Let people request films and series that aren’t here yet. Tachyon can do it on its own (an indexer plus a download client such as SchroDrive), or hand requests to Seerr."
      />
      <SearchBanner />
      <Card title="Queue">
        <Async q={all}>
          {(d) =>
            d.items.length === 0 ? (
              <p className="ad-muted">No requests yet.</p>
            ) : (
              <>
              <div className="ad-chips" role="group" aria-label="Show">
                {FILTERS.map((f) => {
                  const n = d.items.filter(f.is).length;
                  return <button key={f.label} type="button" className={`chip focusable ${filter === f ? 'is-on' : ''}`} aria-pressed={filter === f} onClick={() => setFilter(f)}>{f.label} {n}</button>;
                })}
              </div>
              {!d.items.some(filter.is) && <p className="ad-muted">None right now.</p>}
              <TableWrap><table className="ad-table">
                <thead><tr><th>Title</th><th>Who</th><th>When</th><th>Status</th><th><span className="sr-only">Actions</span></th></tr></thead>
                <tbody>
                  {d.items.filter(filter.is).map((r) => (
                    <tr key={r.id}>
                      <td>{r.title}{r.year ? ` (${r.year})` : ''} <span className="ad-muted">{r.mediaType === 'tv' ? 'Series' : 'Film'}</span>
                        {r.mediaType === 'tv' && <div className="ad-muted ad-small">{requestParts(r)}{r.fulfilled && r.fulfilled.length > 0 ? ` (${r.fulfilled.length} in)` : ''}</div>}
                      </td>
                      <td>{r.user}</td>
                      <td>{new Date(r.createdAt).toLocaleDateString()}</td>
                      <td>
                        <Pill tone={tone(r.status)} title={r.detail ?? undefined}>{statusLabel[r.status] ?? r.status}</Pill>
                        {r.hiddenTitleId && r.progress ? <div className="ad-small">{r.progress.label}</div> : r.progress && ['sent', 'queued', 'downloading', 'copying'].includes(r.progress.state) ? <RequestProgress progress={r.progress} /> : r.detail && <div className="ad-muted ad-small">{r.detail}</div>}
                      </td>
                      <td className="ad-actions">
                        {r.backend === 'native' && r.status === 'pending' && (
                          <>
                            <button type="button" className="btn btn-sm btn-primary focusable" onClick={() => decide.mutate({ id: r.id, action: 'approve' })}>Approve</button>
                            <button type="button" className="btn btn-sm focusable" onClick={() => decide.mutate({ id: r.id, action: 'decline' })}>Decline</button>
                          </>
                        )}
                        {r.backend === 'native' && (r.status === 'failed' || r.status === 'sent' || r.status === 'declined') && (
                          <button type="button" className="btn btn-sm focusable" onClick={() => decide.mutate({ id: r.id, action: 'retry' })}>{r.status === 'declined' ? 'Approve' : 'Try again'}</button>
                        )}
                        {r.hiddenTitleId && (
                          <button type="button" className="btn btn-sm btn-primary focusable" disabled={showIt.isPending} onClick={() => showIt.mutate(r.hiddenTitleId!)}>Show it anyway</button>
                        )}
                        {skippable(r) && !r.hiddenTitleId && (
                          <button type="button" className="btn btn-sm focusable" disabled={first.isPending} onClick={() => first.mutate(r.id)}>Skip the queue</button>
                        )}
                        {r.backend === 'native' && (r.status === 'failed' || r.status === 'sent') && (
                          <button type="button" className="btn btn-sm focusable" onClick={() => setPicking(r)}>Pick a release</button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table></TableWrap>
              </>
            )
          }
        </Async>
      </Card>
      <Card title="How requests work">
        <form
          className="ad-form"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate(body(), {
              onSuccess: () => {
                setKey('');
                setIx((x) => ({ ...x, apiKey: '' }));
                setCl((x) => ({ ...x, password: '' }));
              },
            });
          }}
        >
          <Toggle checked={enabled} onChange={setEnabled} label="Allow requests" description="Profiles with a rating limit can’t request." />
          <Toggle checked={autoAdmin} onChange={setAutoAdmin} label="Approve admin requests automatically" description="Admins’ own requests skip the approval queue. People with their own approval settings are set under Users." />
          <Toggle checked={perAccount} onChange={setPerAccount} label="Share requests across an account’s profiles" description="Off: each profile sees only its own requests, and request limits count per profile. On: everything an account requests is shared by its profiles and counted together." />
          <Field label="Default film limit" hint="Requests per person per period; leave empty for no limit. Set per person under Users.">
            <span className="ad-inline">
              <input className="ad-input" inputMode="numeric" aria-label="Films allowed" value={mq.limit} onChange={(e) => setMq({ ...mq, limit: e.target.value })} placeholder="No limit" />
              <input className="ad-input" inputMode="numeric" aria-label="Number of days" value={mq.days} onChange={(e) => setMq({ ...mq, days: e.target.value })} placeholder="Days (7)" />
            </span>
          </Field>
          <Field label="Default season limit" hint="Series requests count by season.">
            <span className="ad-inline">
              <input className="ad-input" inputMode="numeric" aria-label="Seasons allowed" value={sq.limit} onChange={(e) => setSq({ ...sq, limit: e.target.value })} placeholder="No limit" />
              <input className="ad-input" inputMode="numeric" aria-label="Number of days" value={sq.days} onChange={(e) => setSq({ ...sq, days: e.target.value })} placeholder="Days (7)" />
            </span>
          </Field>
          <Field label="Handled by">
            <select className="ad-input" value={mode} onChange={(e) => setMode(e.target.value as 'native' | 'seerr')}>
              <option value="native">Tachyon (no Seerr, Radarr or Sonarr)</option>
              <option value="seerr">Seerr (Overseerr, Jellyseerr)</option>
            </select>
          </Field>
          {native ? (
            <>
              <Toggle checked={auto} onChange={setAuto} label="Approve requests automatically" description="Off: someone who manages requests approves each one first (Requests page)." />
              <h3 className="ad-subhead">Indexer</h3>
              <Field label="Kind">
                <select className="ad-input" value={ix.kind} onChange={(e) => setIx({ ...ix, kind: e.target.value })}>
                  <option value="schrodrive">SchroDrive (its own indexers, Prowlarr or Jackett)</option>
                  <option value="prowlarr">Prowlarr</option>
                  <option value="jackett">Jackett</option>
                </select>
              </Field>
              <Field label="Address" hint={ix.kind === 'schrodrive' ? 'For example http://192.168.1.124:8978' : ix.kind === 'prowlarr' ? 'For example http://host:9696' : 'For example http://host:9117'}>
                <input className="ad-input" type="url" value={ix.url} onChange={(e) => setIx({ ...ix, url: e.target.value })} placeholder="http://host:port" />
              </Field>
              <Field label="API key" hint={cfg.data?.indexer.hasKey ? 'A key is saved. Leave blank to keep it.' : ix.kind === 'schrodrive' ? 'Only when SchroDrive has SCHRODRIVE_API_KEY set.' : 'Settings → General → API Key'}>
                <input className="ad-input" type="password" autoComplete="off" value={ix.apiKey} onChange={(e) => setIx({ ...ix, apiKey: e.target.value })} />
              </Field>
              <div className="ad-form-actions">
                <TestButton label="Test indexer" body={() => ({ ...body(), target: 'indexer' })} describe={(r) => `Answered · ${r.results ?? 0} results for a test search`} />
              </div>
              <h3 className="ad-subhead">Private trackers</h3>
              <PrivateTrackers value={trackers} onChange={setTrackers} />
              <h3 className="ad-subhead">Download client</h3>
              <Field label="Kind" hint="qBittorrent’s API also works for rdt-client and Decypharr.">
                <select className="ad-input" value={cl.kind} onChange={(e) => setCl({ ...cl, kind: e.target.value })}>
                  <option value="schrodrive">SchroDrive (adds to your debrid services)</option>
                  <option value="qbittorrent">qBittorrent API</option>
                </select>
              </Field>
              <Field label="Address">
                <input className="ad-input" type="url" value={cl.url} onChange={(e) => setCl({ ...cl, url: e.target.value })} placeholder="http://host:port" />
              </Field>
              {cl.kind === 'schrodrive' && (ix.kind !== 'schrodrive' || ix.url !== cl.url) && (
                <Field label="API key" hint={cfg.data?.client.hasPassword ? 'A key is saved. Leave blank to keep it.' : 'Only when SchroDrive has SCHRODRIVE_API_KEY set.'}>
                  <input className="ad-input" type="password" autoComplete="off" value={cl.password} onChange={(e) => setCl({ ...cl, password: e.target.value })} />
                </Field>
              )}
              {cl.kind === 'schrodrive' && (
                <Toggle checked={cl.fallback} onChange={(fallback) => setCl({ ...cl, fallback })} label="Use your own disk when debrid can’t get it" description="On: debrid first, then SchroDrive’s own torrent client. Off: debrid only, so private trackers aren’t used. You can choose differently when you pick a release by hand." />
              )}
              {cl.kind === 'qbittorrent' && (
                <>
                  <Field label="Username">
                    <input className="ad-input" autoComplete="off" value={cl.username} onChange={(e) => setCl({ ...cl, username: e.target.value })} />
                  </Field>
                  <Field label="Password" hint={cfg.data?.client.hasPassword ? 'A password is saved. Leave blank to keep it.' : undefined}>
                    <input className="ad-input" type="password" autoComplete="off" value={cl.password} onChange={(e) => setCl({ ...cl, password: e.target.value })} />
                  </Field>
                  <Field label="Category" hint="Optional.">
                    <input className="ad-input" value={cl.category} onChange={(e) => setCl({ ...cl, category: e.target.value })} placeholder="tachyon" />
                  </Field>
                </>
              )}
              <div className="ad-form-actions">
                <TestButton label="Test download client" body={() => ({ ...body(), target: 'client' })} describe={(r) => `Connected${r.version ? ` · ${r.version}` : ''}`} />
              </div>
              <h3 className="ad-subhead">Quality</h3>
              <Field label="Preferred resolution">
                <select className="ad-input" value={q.resolution} onChange={(e) => setQ({ ...q, resolution: e.target.value })}>
                  <option value="2160">4K</option>
                  <option value="1080">1080p</option>
                  <option value="720">720p</option>
                  <option value="0">No preference</option>
                </select>
              </Field>
              <Field label="Largest film (GB)" hint="0 for no limit.">
                <input className="ad-input" inputMode="decimal" value={q.maxMovieGb} onChange={(e) => setQ({ ...q, maxMovieGb: e.target.value })} />
              </Field>
              <Field label="Largest episode (GB)" hint="Season packs may be this times their episode count. 0 for no limit.">
                <input className="ad-input" inputMode="decimal" value={q.maxEpisodeGb} onChange={(e) => setQ({ ...q, maxEpisodeGb: e.target.value })} />
              </Field>
              <Field label="Fewest seeders" hint="Releases with fewer are a last resort. A season is put together from its episodes before a pack like that. 0 for no minimum.">
                <input className="ad-input" inputMode="numeric" value={q.minSeeders} onChange={(e) => setQ({ ...q, minSeeders: e.target.value })} />
              </Field>
              <Field label="Skip releases with these words" hint="Comma separated. Cams, telesyncs, screeners and samples are always skipped.">
                <input className="ad-input" value={q.exclude} onChange={(e) => setQ({ ...q, exclude: e.target.value })} placeholder="dubbed, hardsubs" />
              </Field>
            </>
          ) : (
            <>
              <Field label="Seerr address" hint="For example http://192.168.1.124:5055">
                <input className="ad-input" type="url" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="http://host:5055" />
              </Field>
              <Field label="API key" hint={cfg.data?.hasKey ? 'A key is saved. Leave blank to keep it.' : 'Seerr → Settings → General → API Key'}>
                <input className="ad-input" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} />
              </Field>
              <div className="ad-form-actions">
                <TestButton label="Test connection" body={body} describe={(r) => `Connected${r.version ? ` · Seerr ${r.version}` : ''}`} />
              </div>
            </>
          )}
          <div className="ad-form-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={save.isPending}>Save</button>
          </div>
        </form>
      </Card>
      {picking && <ReleasePicker request={picking} onClose={() => setPicking(null)} />}
    </>
  );
}
