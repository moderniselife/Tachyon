import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import type { SubtitlesConfig, SubtitlesConfigInput, SubtitlesTest } from '../../api/subtitles';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct, useSessions, useSettings, useStats } from '../api';
import { Donut } from '../charts';
import { fmtCount, methodLabel } from '../format';
import { Async, Card, Field, PageHeader, Pill, Stat, Toggle } from '../ui';
import { SettingsForm } from './Settings';
import type { Method } from '../types';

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
          <OpenSubtitlesCard />
        </div>
      </div>
    </>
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
        <Toggle checked={enabled} onChange={setEnabled} label="Find subtitles" description="Adds “Find subtitles…” to the player’s subtitles menu." />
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
