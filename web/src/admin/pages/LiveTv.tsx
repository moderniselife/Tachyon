import { useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import type { Channel } from '../../api/livetv';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAct, useSettings } from '../api';
import { SettingsForm } from './Settings';
import { Async, Card, Field, Modal, PageHeader, Pill, Toggle, useConfirm, TableWrap } from '../ui';
import { DirectoryModal, DiscoverModal, PlaylistsModal, ScanModal, SignalCard, type DiscoveredDevice } from './LiveTvDevices';

export interface AdminTuner {
  id: string;
  name: string;
  kind: 'hdhomerun' | 'm3u';
  url: string;
  xmltvUrl: string | null;
  tunerCount: number;
  deviceTranscode?: string | null;
  enabled: boolean;
  origin: 'config' | 'admin';
  lastRefreshAt: string | null;
  lastError: string | null;
  channelCount: number;
  programmeCount: number;
  inUse?: number;
  liveViewers?: number;
  recordings?: number;
}

interface LiveRun {
  channelId: string;
  tunerId: string;
  viewers: number;
  method: string;
  startedSecsAgo: number;
}

const tunersKey = ['admin', 'livetv', 'tuners'];
const channelsKey = ['admin', 'livetv', 'channels'];

/** "3 min ago" style text for a refresh time. */
export function ago(iso: string | null, now = Date.now()): string {
  if (!iso) return 'never';
  const s = Math.max(0, Math.round((now - new Date(iso).getTime()) / 1000));
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86_400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86_400)} d ago`;
}

function TunerForm({ tuner, onClose }: { tuner?: AdminTuner; onClose: () => void }) {
  const fromConfig = tuner?.origin === 'config';
  const [name, setName] = useState(tuner?.name ?? '');
  const [kind, setKind] = useState<'hdhomerun' | 'm3u'>(tuner?.kind ?? 'hdhomerun');
  const [url, setUrl] = useState(tuner?.url ?? '');
  const [xmltv, setXmltv] = useState(tuner?.xmltvUrl ?? '');
  const [count, setCount] = useState(tuner?.tunerCount ? String(tuner.tunerCount) : '');
  const [transcode, setTranscode] = useState(tuner?.deviceTranscode ?? '');
  const [finding, setFinding] = useState(false);
  const save = useAct(
    (b: Record<string, unknown>) => (tuner ? api.patch(`/admin/livetv/tuners/${tuner.id}`, b) : api.post('/admin/livetv/tuners', b)),
    [tunersKey, channelsKey, ['livetv']],
    tuner ? 'Tuner saved.' : 'Tuner added. Its channels and guide load in the background.',
  );
  const body = () => ({
    ...(tuner ? {} : { kind }),
    name: name.trim(),
    url: url.trim(),
    xmltvUrl: xmltv.trim() || null,
    ...(count.trim() ? { tunerCount: Number(count) } : {}),
    ...(kind === 'hdhomerun' ? { deviceTranscode: transcode } : {}),
  });
  const valid = name.trim() && /^https?:\/\//.test(url.trim()) && (!count.trim() || Number(count) > 0);
  return (
    <Modal
      side
      title={tuner ? `Edit ${tuner.name}` : 'Add a tuner'}
      onClose={onClose}
      onSubmit={(e) => {
        e.preventDefault();
        if (valid) save.mutate(body(), { onSuccess: onClose });
      }}
      footer={<><button type="button" className="btn focusable" onClick={onClose}>Cancel</button><button type="submit" className="btn btn-primary focusable" disabled={!valid || save.isPending || fromConfig}>Save</button></>}
    >
      {fromConfig && <p className="ad-muted">This tuner comes from tachyon.toml. Change it there; here you can only turn it on or off.</p>}
      <Field label="Name"><input className="ad-input" value={name} onChange={(e) => setName(e.target.value)} disabled={fromConfig} /></Field>
      {!tuner && (
        <Field label="Kind">
          <select className="ad-input" value={kind} onChange={(e) => setKind(e.target.value as 'hdhomerun' | 'm3u')}>
            <option value="hdhomerun">HDHomeRun (or a tuner that emulates one)</option>
            <option value="m3u">M3U playlist</option>
          </select>
        </Field>
      )}
      {!tuner && kind === 'hdhomerun' && (
        <div className="ad-form-actions">
          <button type="button" className="btn btn-sm focusable" onClick={() => setFinding(true)}>Find on my network</button>
        </div>
      )}
      <Field label={kind === 'm3u' ? 'Playlist URL' : 'Device URL'} hint={kind === 'm3u' ? 'http://host/playlist.m3u' : 'http://192.168.1.124:5005'}>
        <input className="ad-input" value={url} onChange={(e) => setUrl(e.target.value)} disabled={fromConfig} spellCheck={false} />
      </Field>
      <Field label="Guide (XMLTV) URL" hint={kind === 'hdhomerun' ? 'Leave blank to use the device’s /epg.xml' : 'Optional'}>
        <input className="ad-input" value={xmltv} onChange={(e) => setXmltv(e.target.value)} disabled={fromConfig} spellCheck={false} />
      </Field>
      <Field label="Simultaneous streams" hint={kind === 'hdhomerun' ? 'Blank: read from the device' : 'Blank: 4'}>
        <input className="ad-input" inputMode="numeric" value={count} onChange={(e) => setCount(e.target.value.replace(/\D/g, ''))} disabled={fromConfig} />
      </Field>
      {kind === 'hdhomerun' && (
        <Field label="Transcode on the device" hint="Only HDHomeRun models with a built-in transcoder (EXTEND, SCRIBE). Leave off otherwise.">
          <select className="ad-input" value={transcode} onChange={(e) => setTranscode(e.target.value)} disabled={fromConfig}>
            <option value="">Off: Tachyon converts the stream if needed</option>
            <option value="mobile">Mobile</option>
            <option value="internet720">Internet 720p</option>
            <option value="internet480">Internet 480p</option>
            <option value="internet360">Internet 360p</option>
            <option value="internet240">Internet 240p</option>
            <option value="heavy">Heavy (original quality, H.264)</option>
          </select>
        </Field>
      )}
      {finding && (
        <DiscoverModal
          onClose={() => setFinding(false)}
          onPick={(d: DiscoveredDevice) => {
            setName((n) => n || d.name?.trim() || `HDHomeRun ${d.deviceId}`);
            setUrl(d.baseUrl);
            if (d.tunerCount) setCount(String(d.tunerCount));
          }}
        />
      )}
    </Modal>
  );
}

function Tuners() {
  const q = useQuery({ queryKey: tunersKey, queryFn: ({ signal }) => api.get<{ items: AdminTuner[]; recordingsDir?: string }>('/admin/livetv/tuners', undefined, signal), refetchInterval: 15_000 });
  const [edit, setEdit] = useState<AdminTuner | 'new' | null>(null);
  const [finding, setFinding] = useState(false);
  const [folder, setFolder] = useState(false);
  const [playlists, setPlaylists] = useState(false);
  const [scanning, setScanning] = useState<AdminTuner | null>(null);
  const [signal, setSignal] = useState<AdminTuner | null>(null);
  const confirm = useConfirm();
  const toggle = useAct((t: AdminTuner) => api.patch(`/admin/livetv/tuners/${t.id}`, { enabled: !t.enabled }), [tunersKey, channelsKey, ['livetv']]);
  const refresh = useAct((t: AdminTuner | null) => api.post(t ? `/admin/livetv/tuners/${t.id}/refresh` : '/admin/livetv/refresh'), [tunersKey], 'Refreshing channels and guide.');
  const remove = useAct((t: AdminTuner) => api.del(`/admin/livetv/tuners/${t.id}`), [tunersKey, channelsKey, ['livetv']], 'Tuner removed.');
  return (
    <Card
      title="Tuners"
      actions={<><button type="button" className="btn btn-sm focusable" onClick={() => setFinding(true)}>Find tuners on my network</button><button type="button" className="btn btn-sm focusable" onClick={() => setFolder(true)}>Add from a folder</button><button type="button" className="btn btn-sm focusable" onClick={() => setPlaylists(true)}>Add M3U playlists</button><button type="button" className="btn btn-sm focusable" onClick={() => refresh.mutate(null)}>Refresh all</button><button type="button" className="btn btn-sm btn-primary focusable" onClick={() => setEdit('new')}>Add tuner</button></>}
    >
      <Async q={q}>
        {(d) =>
          d.items.length === 0 ? (
            <p className="ad-muted">No tuners. Add an HDHomeRun (or a tuner app that emulates one) or an M3U playlist.</p>
          ) : (
            <ul className="tv-tuners">
              {d.items.map((t) => (
                <li key={t.id} className={t.enabled ? '' : 'is-off'}>
                  <div className="tv-tuner-head">
                    <strong>{t.name}</strong>
                    <Pill tone="muted">{t.kind === 'm3u' ? 'M3U' : 'HDHomeRun'}</Pill>
                    {t.origin === 'config' && <Pill tone="muted" title="Defined in tachyon.toml">config</Pill>}
                    {t.lastError ? <Pill tone="bad" title={t.lastError}>Error</Pill> : t.enabled ? <Pill tone="ok">OK</Pill> : <Pill tone="muted">Off</Pill>}
                  </div>
                  <div className="ad-muted tv-tuner-meta">
                    <span className="ad-mono">{t.url}</span>
                    <span>{t.channelCount} channels · {t.programmeCount.toLocaleString('en-US')} guide entries · {t.inUse ?? 0}/{t.tunerCount} in use · refreshed {ago(t.lastRefreshAt)}</span>
                    {t.lastError && <span className="tv-tuner-error">{t.lastError}</span>}
                  </div>
                  <div className="ad-form-actions">
                    <Toggle checked={t.enabled} onChange={() => toggle.mutate(t)} label="Enabled" />
                    <button type="button" className="btn btn-sm focusable" onClick={() => refresh.mutate(t)}>Refresh</button>
                    {t.kind === 'hdhomerun' && <button type="button" className="btn btn-sm focusable" onClick={() => setScanning(t)}>Scan channels</button>}
                    {t.kind === 'hdhomerun' && <button type="button" className="btn btn-sm focusable" onClick={() => setSignal(signal?.id === t.id ? null : t)}>Signal</button>}
                    <button type="button" className="btn btn-sm focusable" onClick={() => setEdit(t)}>Edit</button>
                    {t.origin !== 'config' && (
                      <button
                        type="button"
                        className="btn btn-sm focusable"
                        onClick={async () => {
                          if (await confirm({ title: `Remove ${t.name}?`, body: 'Its channels and guide go too. Recordings already made stay.', confirmLabel: 'Remove', danger: true })) remove.mutate(t);
                        }}
                      >
                        Remove
                      </button>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )
        }
      </Async>
      {edit && <TunerForm tuner={edit === 'new' ? undefined : edit} onClose={() => setEdit(null)} />}
      {finding && <DiscoverModal onClose={() => setFinding(false)} />}
      {folder && <DirectoryModal onClose={() => setFolder(false)} />}
      {playlists && <PlaylistsModal onClose={() => setPlaylists(false)} />}
      {scanning && <ScanModal tunerId={scanning.id} name={scanning.name} onClose={() => setScanning(null)} />}
      {signal && <SignalCard tunerId={signal.id} name={signal.name} onClose={() => setSignal(null)} />}
    </Card>
  );
}

function Channels() {
  const q = useQuery({ queryKey: channelsKey, queryFn: ({ signal }) => api.get<{ items: Channel[] }>('/admin/livetv/channels', undefined, signal) });
  const [filter, setFilter] = useState('');
  const toggle = useAct((c: Channel) => api.patch(`/admin/livetv/channels/${c.id}`, { enabled: !c.enabled }), [channelsKey, ['livetv']]);
  const shown = useMemo(() => {
    const f = filter.trim().toLowerCase();
    return (q.data?.items ?? []).filter((c) => !f || c.name.toLowerCase().includes(f) || c.number.includes(f) || c.tunerName.toLowerCase().includes(f));
  }, [q.data, filter]);
  return (
    <Card title="Channels" actions={<input className="ad-input" placeholder="Filter channels" value={filter} onChange={(e) => setFilter(e.target.value)} aria-label="Filter channels" />}>
      <Async q={q}>
        {(d) => (
          <>
            <p className="ad-muted">{d.items.filter((c) => c.enabled).length} of {d.items.length} channels shown to viewers. Turning one off hides it from the guide and apps.</p>
            <TableWrap>
              <table className="ad-table ad-table-tight is-numbered">
                <thead><tr><th>#</th><th>Channel</th><th>Tuner</th><th>Group</th><th>Shown</th></tr></thead>
                <tbody>
                  {shown.slice(0, 500).map((c) => (
                    <tr key={c.id}>
                      <td className="ad-mono">{c.number}</td>
                      <td>{c.name}{c.hd && <> <Pill tone="muted">HD</Pill></>}</td>
                      <td>{c.tunerName}</td>
                      <td className="ad-muted">{c.groupTitle ?? ''}</td>
                      <td><Toggle checked={c.enabled} onChange={() => toggle.mutate(c)} label={`Show ${c.name}`} /></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </TableWrap>
          </>
        )}
      </Async>
    </Card>
  );
}

function Sessions() {
  const tuners = useQuery({ queryKey: tunersKey, queryFn: ({ signal }) => api.get<{ items: AdminTuner[] }>('/admin/livetv/tuners', undefined, signal) });
  const channels = useQuery({ queryKey: channelsKey, queryFn: ({ signal }) => api.get<{ items: Channel[] }>('/admin/livetv/channels', undefined, signal) });
  const chName = (id: string) => channels.data?.items.find((c) => c.id === id)?.name ?? `Channel ${id}`;
  const tuName = (id: string) => tuners.data?.items.find((t) => t.id === id)?.name ?? `Tuner ${id}`;
  const q = useQuery({ queryKey: ['admin', 'livetv', 'sessions'], queryFn: ({ signal }) => api.get<{ items: LiveRun[] }>('/admin/livetv/sessions', undefined, signal), refetchInterval: 10_000 });
  return (
    <Card title="Watching now">
      <Async q={q}>
        {(d) =>
          d.items.length === 0 ? (
            <p className="ad-muted">Nobody is watching live TV.</p>
          ) : (
            <ul className="tv-runs">
              {d.items.map((r, i) => <li key={`${r.channelId}-${i}`}><strong>{chName(r.channelId)}</strong> <span className="ad-muted">{tuName(r.tunerId)} · {r.viewers} watching · {r.method} · {Math.round(r.startedSecsAgo / 60)} min</span></li>)}
            </ul>
          )
        }
      </Async>
    </Card>
  );
}

function LiveTvSettings() {
  const q = useSettings();
  return <Async q={q}>{(d) => <SettingsForm data={d} groups={['livetv']} title="Guide and recording" />}</Async>;
}

export default function LiveTvAdmin() {
  usePageTitle('Live TV');
  return (
    <>
      <PageHeader title="Live TV" subtitle="Tuners, their channels and guide, and who is watching." />
      <Tuners />
      <Sessions />
      <LiveTvSettings />
      <Channels />
    </>
  );
}
