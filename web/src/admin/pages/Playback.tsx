import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { QUALITIES, stateLabel, useAdminDeleteDownload, useAdminDownloads, type AdminDownloads } from '../../api/downloads';
import { fmtBytes } from '../../lib/format';
import type { SubtitlesConfig, SubtitlesConfigInput, SubtitlesTest } from '../../api/subtitles';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct, useSessions, useSettings, useStats, useWorkers } from '../api';
import { Donut } from '../charts';
import { fmtCount, fmtHeartbeat, fmtUptime, hwLabel, methodLabel, videoEncoders } from '../format';
import { Async, Card, Empty, Field, PageHeader, Pill, Stat, Toggle, TableWrap } from '../ui';
import { SettingsForm } from './Settings';
import type { Method, WorkersResponse } from '../types';

const COLOR: Record<Method, string> = { direct: '#5EEAD4', remux: '#7C9CFF', transcode: '#F0B35A' };

export default function Playback() {
  usePageTitle('Playback');
  const settings = useSettings();
  const stats = useStats(30);
  const sessions = useSessions();
  const live = sessions.data ?? [];
  const count = (m: Method) => live.filter((s) => s.method === m).length;
  return (
    <>
      <PageHeader title="Playback" subtitle="Limits for transcoding, and how streams are being delivered." />
      <div className="ad-grid">
        <div className="ad-stats ad-span-3">
          <Stat label="Streaming now" value={live.length} />
          <Stat label="Direct play" value={count('direct')} tone="ok" hint="no work for the server" />
          <Stat label="Remux" value={count('remux')} tone="accent" hint="repackaged, not re-encoded" />
          <Stat label="Transcode" value={count('transcode')} tone="warn" hint="re-encoded" />
        </div>
        <Card title="Delivery, last 30 days" className="ad-span-1">
          <Async q={stats}>
            {(s) =>
              s.byMethod.length ? (
                <Donut ariaLabel="Plays by delivery method over 30 days" slices={s.byMethod.map((m) => ({ key: m.method, label: methodLabel(m.method), value: m.plays, color: COLOR[m.method] ?? '#94A3B8' }))} centre={<><strong>{fmtCount(s.totals.plays)}</strong><span>plays</span></>} />
              ) : (
                <p className="ad-muted">No plays yet.</p>
              )
            }
          </Async>
        </Card>
        <div className="ad-span-2">
          <Async q={settings}>{(d) => <SettingsForm data={d} groups={['playback']} title="Transcoding limits" />}</Async>
        </div>
        <div className="ad-span-3">
          <Async q={settings}>{(d) => <SettingsForm data={d} groups={['analysis']} title="Background analysis" />}</Async>
        </div>
        <div className="ad-span-3">
          <WorkersCard />
        </div>
        <div className="ad-span-3">
          <DownloadsCard />
        </div>
        <div className="ad-span-3">
          <OpenSubtitlesCard />
          <SubtitleProvidersCard />
        </div>
      </div>
    </>
  );
}

/** Remote transcode workers (`tachyon worker`): what they can do, how busy they are, if they are alive. */
function WorkersCard() {
  const q = useWorkers();
  return (
    <Card title="Transcode workers">
      <Async q={q}>{(d) => <WorkersBody data={d} />}</Async>
    </Card>
  );
}

function WorkersBody({ data }: { data: WorkersResponse }) {
  if (!data.enabled) {
    return (
      <Empty>
        Transcode workers are off. Set <code>worker_key</code> in the server config, then run <code>tachyon worker --server URL --key KEY</code> on a machine with a GPU.
      </Empty>
    );
  }
  if (data.workers.length === 0) {
    return (
      <Empty>
        No workers have registered yet. On another machine run <code>tachyon worker --server URL --key KEY --hwaccel nvenc</code>.
      </Empty>
    );
  }
  const slots = data.workers.filter((w) => w.online).reduce((n, w) => n + w.slots, 0);
  const used = data.workers.filter((w) => w.online).reduce((n, w) => n + w.slotsInUse, 0);
  return (
    <>
      <p className="ad-muted">{`${used} of ${slots} worker slots in use. Transcodes go to a worker when one has a free slot and the right encoder; if it stops responding, the server finishes the job itself.`}</p>
      <TableWrap>
        <table className="ad-table ad-table-tight">
          <caption className="sr-only">Transcode workers</caption>
          <thead>
            <tr>
              <th scope="col">Worker</th>
              <th scope="col">Acceleration</th>
              <th scope="col">Encoders</th>
              <th scope="col" className="is-r">Slots</th>
              <th scope="col">Last heartbeat</th>
              <th scope="col">Status</th>
            </tr>
          </thead>
          <tbody>
            {data.workers.map((w) => (
              <tr key={w.id}>
                <td>
                  <strong>{w.name}</strong>
                  <div className="ad-muted">{`connected ${fmtUptime(w.connectedSecs)}${w.version ? ` · v${w.version}` : ''}`}</div>
                </td>
                <td>{hwLabel(w.hwaccel)}</td>
                <td>{videoEncoders(w.encoders).join(', ') || '—'}</td>
                <td className="is-r">{`${w.slotsInUse} / ${w.slots}`}</td>
                <td>{fmtHeartbeat(w.lastHeartbeatAgoSecs)}</td>
                <td>
                  <Pill tone={w.online ? (w.slotsInUse > 0 ? 'warn' : 'ok') : 'bad'}>{w.online ? (w.slotsInUse > 0 ? 'Transcoding' : 'Idle') : 'Offline'}</Pill>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </TableWrap>
    </>
  );
}

/** Offline downloads: every profile's jobs, the cache budget, and whether viewers are holding conversions back. */
function DownloadsCard() {
  const q = useAdminDownloads();
  return (
    <Card title="Offline downloads">
      <Async q={q}>{(d) => <DownloadsBody data={d} />}</Async>
    </Card>
  );
}

function DownloadsBody({ data }: { data: AdminDownloads }) {
  const del = useAdminDeleteDownload();
  const pct = data.budgetBytes > 0 ? Math.min(100, Math.round((data.usedBytes / data.budgetBytes) * 100)) : 0;
  return (
    <>
      <p className="ad-muted">
        {`${fmtBytes(data.usedBytes, 1)} of ${fmtBytes(data.budgetBytes, 0)} used (${pct}%). Up to ${data.transcodes} conversion${data.transcodes === 1 ? '' : 's'} at a time; ${data.running} running${data.paused ? ', paused because viewers are using every transcode slot' : ''}. Finished downloads nobody has fetched for 7 days are removed when space is needed.`}
      </p>
      {data.items.length === 0 ? (
        <Empty>No one has downloaded anything yet.</Empty>
      ) : (
        <TableWrap>
          <table className="ad-table ad-table-tight">
            <caption className="sr-only">Offline downloads</caption>
            <thead>
              <tr>
                <th scope="col">Title</th>
                <th scope="col">Profile</th>
                <th scope="col">Quality</th>
                <th scope="col" className="is-r">Size</th>
                <th scope="col">Status</th>
                <th scope="col"><span className="sr-only">Actions</span></th>
              </tr>
            </thead>
            <tbody>
              {data.items.map((j) => (
                <tr key={j.id}>
                  <td>
                    <strong>{j.title}</strong>
                    {j.subtitle && <div className="ad-muted">{j.subtitle}</div>}
                  </td>
                  <td>{j.profile}<div className="ad-muted">{j.user}</div></td>
                  <td>{QUALITIES[j.quality].label}</td>
                  <td className="is-r">{j.sizeBytes ?? j.estimatedBytes ? fmtBytes((j.sizeBytes ?? j.estimatedBytes) as number, 1) : '\u2014'}</td>
                  <td><Pill tone={j.state === 'ready' ? 'ok' : j.state === 'failed' ? 'bad' : 'warn'}>{stateLabel(j)}</Pill></td>
                  <td className="is-r"><button type="button" className="btn focusable" disabled={del.isPending} onClick={() => del.mutate(j.id)}>Delete</button></td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableWrap>
      )}
    </>
  );
}

/** SubDL, Gestdown and SubSource, searched alongside OpenSubtitles. Keys are never sent back. */
function SubtitleProvidersCard() {
  const cfg = useQuery({ queryKey: ['admin', 'subtitles'], queryFn: ({ signal }) => api.get<SubtitlesConfig>('/admin/subtitles/config', undefined, signal) });
  // null until touched: an untouched switch is not saved, so pasting a key turns its provider on
  const [subdl, setSubdl] = useState<boolean | null>(null);
  const [gestdown, setGestdown] = useState<boolean | null>(null);
  const [subsource, setSubsource] = useState<boolean | null>(null);
  const [subdlKey, setSubdlKey] = useState('');
  const [subsourceKey, setSubsourceKey] = useState('');
  const save = useAct((b: SubtitlesConfigInput) => api.put<SubtitlesConfig>('/admin/subtitles/config', b), [['admin', 'subtitles'], ['subtitles']], 'Subtitle providers saved.');
  const part = (on: boolean | null, key = '') => ({ ...(on === null ? {} : { enabled: on }), ...(key ? { apiKey: key } : {}) });
  const keyHint = (has: boolean | undefined, from: string) => (has ? 'A key is saved. Leave blank to keep it.' : from);
  return (
    <Card title="More subtitle providers">
      <p className="ad-muted">Searched at the same time as OpenSubtitles, in one list, most popular first. They keep working when OpenSubtitles has no downloads left.</p>
      <form
        className="ad-form"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate(
            { subdl: part(subdl, subdlKey), gestdown: part(gestdown), subsource: part(subsource, subsourceKey) },
            {
              onSuccess: () => {
                setSubdlKey('');
                setSubsourceKey('');
                setSubdl(null);
                setGestdown(null);
                setSubsource(null);
              },
            },
          );
        }}
      >
        <Toggle checked={gestdown ?? cfg.data?.gestdown?.enabled ?? false} onChange={setGestdown} label="Gestdown" description="TV episodes only. No account or key needed." />
        <Toggle checked={subdl ?? cfg.data?.subdl?.enabled ?? false} onChange={setSubdl} label="SubDL" description="Films and TV. Needs a free API key from subdl.com." />
        <Field label="SubDL API key" hint={keyHint(cfg.data?.subdl?.hasKey, 'From your account at subdl.com')}>
          <input className="ad-input" type="password" autoComplete="off" value={subdlKey} onChange={(e) => setSubdlKey(e.target.value)} />
        </Field>
        <Toggle checked={subsource ?? cfg.data?.subsource?.enabled ?? false} onChange={setSubsource} label="SubSource" description="Films and TV. Needs an API key from subsource.net." />
        <Field label="SubSource API key" hint={keyHint(cfg.data?.subsource?.hasKey, 'From the API tab of your account at subsource.net')}>
          <input className="ad-input" type="password" autoComplete="off" value={subsourceKey} onChange={(e) => setSubsourceKey(e.target.value)} />
        </Field>
        <div className="ad-form-actions">
          <button type="submit" className="btn btn-primary focusable" disabled={save.isPending}>Save</button>
        </div>
      </form>
    </Card>
  );
}

/** OpenSubtitles: the key and login are saved here; the secrets are never sent back. */
function OpenSubtitlesCard() {
  const cfg = useQuery({ queryKey: ['admin', 'subtitles'], queryFn: ({ signal }) => api.get<SubtitlesConfig>('/admin/subtitles/config', undefined, signal) });
  const [enabled, setEnabled] = useState(false);
  const [username, setUsername] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [password, setPassword] = useState('');
  const [test, setTest] = useState<SubtitlesTest | null>(null);
  useEffect(() => {
    if (cfg.data) {
      setEnabled(cfg.data.enabled);
      setUsername(cfg.data.username);
    }
  }, [cfg.data]);
  const save = useAct((b: SubtitlesConfigInput) => api.put<SubtitlesConfig>('/admin/subtitles/config', b), [['admin', 'subtitles'], ['subtitles']], 'OpenSubtitles settings saved.');
  const body = (): SubtitlesConfigInput => ({ enabled, username, ...(apiKey ? { apiKey } : {}), ...(password ? { password } : {}) });
  return (
    <Card title="OpenSubtitles">
      <p className="ad-muted">Lets people find and download subtitles for films and episodes. Without an account OpenSubtitles allows only a few downloads a day.</p>
      <form
        className="ad-form"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate(body(), {
            onSuccess: () => {
              setApiKey('');
              setPassword('');
            },
          });
        }}
      >
        <Toggle checked={enabled} onChange={setEnabled} label="Use OpenSubtitles" description="“Find subtitles…” is in the player’s subtitles menu while any provider is on." />
        <Field label="API key" hint={cfg.data?.hasKey ? 'A key is saved. Leave blank to keep it.' : 'Your OpenSubtitles.com API key'}>
          <input className="ad-input" type="password" autoComplete="off" value={apiKey} onChange={(e) => setApiKey(e.target.value)} />
        </Field>
        <Field label="Username" hint="Needed for more than a handful of downloads a day">
          <input className="ad-input" type="text" autoComplete="off" value={username} onChange={(e) => setUsername(e.target.value)} />
        </Field>
        <Field label="Password" hint={cfg.data?.hasPassword ? 'A password is saved. Leave blank to keep it.' : 'Only used to sign in'}>
          <input className="ad-input" type="password" autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} />
        </Field>
        <div className="ad-form-actions">
          <button type="submit" className="btn btn-primary focusable" disabled={save.isPending}>Save</button>
          <button
            type="button"
            className="btn focusable"
            onClick={() => {
              setTest(null);
              api.post<SubtitlesTest>('/admin/subtitles/test', body()).then(setTest, (e) => setTest({ ok: false, error: errorMessage(e) }));
            }}
          >
            Test connection
          </button>
          {test &&
            (test.ok ? (
              <Pill tone="ok">
                {`Connected · ${test.account ? `signed in as ${username}` : 'no account'}`}
                {test.remaining != null ? ` · ${test.remaining} downloads left today` : ''}
              </Pill>
            ) : (
              <Pill tone="bad">{test.error ?? 'Failed'}</Pill>
            ))}
        </div>
      </form>
    </Card>
  );
}
