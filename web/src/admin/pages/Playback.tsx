import { usePageTitle } from '../../lib/usePageTitle';
import { useSessions, useSettings, useStats } from '../api';
import { Donut } from '../charts';
import { fmtCount, methodLabel } from '../format';
import { Async, Card, PageHeader, Stat } from '../ui';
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
      </div>
    </>
  );
}
