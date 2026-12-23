import { useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { fmtBytes } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAct } from '../api';
import TorrentVpn from './TorrentVpn';
import { Async, Card, Empty, Field, Modal, PageHeader, PercentBar, Pill, Stat } from '../ui';

interface Need { ratio: number | null; minutes: number | null; both: boolean }

export interface Torrent {
  hash: string;
  name: string;
  state: string;
  error: string | null;
  private: boolean;
  size: number;
  done: number;
  finished: boolean;
  ratio: number;
  seededSecs: number;
  need: Need | null;
  needMet: boolean;
  leaving: boolean;
  downBps: number;
  upBps: number;
  peers: number;
}

interface Tracker extends Need {
  host: string;
  name: string;
  keepRatio: number | null;
  overall: number | null;
  torrents: number;
  owing: number;
  recovering: boolean;
}

export interface TorrentList {
  configured: boolean;
  enabled: boolean;
  status?: { interface: string | null; freeBytes: number | null; downLimitKbps: number; upLimitKbps: number };
  torrents?: Torrent[];
  trackers?: Tracker[];
}

const STATE: Record<string, string> = {
  finding: 'Finding details', checking: 'Checking files', downloading: 'Downloading', seeding: 'Seeding', paused: 'Paused', done: 'Finished seeding', disk_full: 'Waiting for disk space', error: 'Error',
};
const KEY = [['admin', 'torrents']];
const hours = (m: number) => `${+(m / 60).toFixed(1)}`;

/** One line under a torrent's name. */
export function describe(t: Torrent): string {
  const parts = [`${STATE[t.state] ?? t.state}${t.error ? `: ${t.error}` : ''}${t.leaving ? ', then removed' : ''}`];
  if (t.size > 0) parts.push(t.finished ? fmtBytes(t.size, 1) : `${fmtBytes(t.done, 1)} of ${fmtBytes(t.size, 1)}`);
  if (t.state === 'downloading' || t.state === 'seeding') parts.push(`↓ ${fmtBytes(t.downBps, 1)}/s`, `↑ ${fmtBytes(t.upBps, 1)}/s`, `${t.peers} ${t.peers === 1 ? 'peer' : 'peers'}`);
  parts.push(`ratio ${t.ratio.toFixed(2)}`);
  if (t.need && t.finished) {
    const wants = [t.need.ratio ? `ratio ${t.need.ratio}` : '', t.need.minutes ? `${Math.floor(t.seededSecs / 3600)} of ${hours(t.need.minutes)} hours` : ''].filter(Boolean);
    parts.push(t.needMet ? 'requirement met' : `still needs ${wants.join(t.need.both ? ' and ' : ' or ')}`);
  }
  return parts.join(' · ');
}

const readFile = (f: File) =>
  new Promise<string>((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).replace(/^[^,]*,/, ''));
    r.onerror = () => reject(r.error ?? new Error('Couldn’t read that file'));
    r.readAsDataURL(f);
  });

export default function Downloads() {
  usePageTitle('Downloads');
  const q = useQuery({ queryKey: KEY[0], queryFn: ({ signal }) => api.get<TorrentList>('/admin/torrents', undefined, signal), refetchInterval: 3000 });
  const [removing, setRemoving] = useState<Torrent | null>(null);
  const [rules, setRules] = useState<Tracker | null>(null);
  const act = useAct(({ hash, action }: { hash: string; action: 'pause' | 'resume' }) => api.post(`/admin/torrents/${hash}/${action}`), KEY);
  const remove = useAct(
    ({ hash, files, keepOwing }: { hash: string; files: boolean; keepOwing: boolean }) => api.del<{ removed: boolean }>(`/admin/torrents/${hash}?files=${files}&keepOwing=${keepOwing}`),
    KEY,
    (r) => (r.removed ? 'Removed.' : 'It will be removed once its tracker’s requirement is met.'),
  );
  return (
    <>
      <PageHeader title="Downloads" subtitle="What SchroDrive downloads and seeds on its own disk: torrents debrid couldn’t get, and everything from private trackers." />
      {(q.isError || q.data?.enabled) && <TorrentVpn />}
      <Async q={q}>
        {(d) => {
          if (!d.configured) return <Empty action={<Link to="/admin/requests" className="btn focusable">Set up requests</Link>}>Set SchroDrive as the download client under Requests to see its downloads here.</Empty>;
          if (!d.enabled) return <Empty>Local torrents are off in SchroDrive. Set LOCAL_TORRENTS_ENABLED=true there and restart it.</Empty>;
          const torrents = d.torrents ?? [];
          const sum = (f: (t: Torrent) => number) => torrents.reduce((n, t) => n + f(t), 0);
          return (
            <>
              <div className="ad-stats">
                <Stat label="Downloading" value={torrents.filter((t) => t.state === 'downloading').length} hint={`${fmtBytes(sum((t) => t.downBps), 1)}/s`} />
                <Stat label="Seeding" value={torrents.filter((t) => t.state === 'seeding').length} hint={`${fmtBytes(sum((t) => t.upBps), 1)}/s`} />
                <Stat label="Free space" value={d.status?.freeBytes == null ? '–' : fmtBytes(d.status.freeBytes, 1)} hint={d.status?.interface ? `Traffic only through ${d.status.interface}` : 'No VPN interface set'} />
              </div>
              <Card title="Add a torrent"><AddTorrent /></Card>
              {(d.trackers?.length ?? 0) > 0 && (
                <Card title="Private trackers">
                  <ul className="ad-token-list">
                    {d.trackers!.map((t) => (
                      <li key={t.host} className="ad-token-row">
                        <div>
                          <strong>{t.name}</strong> {t.recovering && <Pill tone="warn">Ratio low, seeding everything</Pill>} {t.owing > 0 && <Pill>{t.owing} still owed</Pill>}
                          <div className="ad-muted ad-small">
                            Overall ratio {t.overall?.toFixed(2) ?? '–'}{t.keepRatio ? `, kept above ${t.keepRatio}` : ''} · each torrent: {[t.ratio ? `ratio ${t.ratio}` : '', t.minutes ? `${hours(t.minutes)} hours` : ''].filter(Boolean).join(t.both ? ' and ' : ' or ') || 'no requirement set'}
                          </div>
                        </div>
                        <button type="button" className="btn btn-sm focusable" aria-label={`Set what ${t.name} asks for`} onClick={() => setRules(t)}>Set</button>
                      </li>
                    ))}
                  </ul>
                </Card>
              )}
              <Card title="Torrents">
                {torrents.length === 0 ? <p className="ad-muted">Nothing here yet.</p> : (
                  <ul className="ad-token-list">
                    {torrents.map((t) => {
                      const stopped = t.state === 'paused' || t.state === 'done';
                      return (
                        <li key={t.hash} className="ad-token-row tor-row">
                          <div className="tor-what">
                            <strong className="tor-name" title={t.name}>{t.name}</strong> {t.private && <Pill>Private</Pill>}
                            {!t.finished && <PercentBar value={t.size ? (t.done / t.size) * 100 : 0} label={t.name} />}
                            <div className="ad-muted ad-small">{describe(t)}</div>
                          </div>
                          <span className="ad-inline">
                            <button type="button" className="btn btn-sm focusable" aria-label={`${stopped ? 'Resume' : 'Pause'} ${t.name}`} onClick={() => act.mutate({ hash: t.hash, action: stopped ? 'resume' : 'pause' })}>{stopped ? 'Resume' : 'Pause'}</button>
                            <button type="button" className="btn btn-sm focusable" aria-label={`Remove ${t.name}`} onClick={() => setRemoving(t)}>Remove</button>
                          </span>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </Card>
              <Card title="Speed limits"><Limits key={`${d.status?.downLimitKbps}/${d.status?.upLimitKbps}`} down={d.status?.downLimitKbps ?? 0} up={d.status?.upLimitKbps ?? 0} /></Card>
            </>
          );
        }}
      </Async>
      {removing && <Remove torrent={removing} onClose={() => setRemoving(null)} onRemove={(files, keepOwing) => { remove.mutate({ hash: removing.hash, files, keepOwing }); setRemoving(null); }} />}
      {rules && <Rules tracker={rules} onClose={() => setRules(null)} />}
    </>
  );
}

function AddTorrent() {
  const [magnet, setMagnet] = useState('');
  const file = useRef<HTMLInputElement>(null);
  const add = useAct((b: { magnet?: string; torrent?: string }) => api.post('/admin/torrents', b), KEY, 'Added.');
  return (
    <form className="ad-inline" onSubmit={(e) => { e.preventDefault(); add.mutate({ magnet: magnet.trim() }, { onSuccess: () => setMagnet('') }); }}>
      <input className="ad-input" aria-label="Magnet link" placeholder="magnet:?xt=…" value={magnet} onChange={(e) => setMagnet(e.target.value)} />
      <button type="submit" className="btn btn-primary focusable" disabled={!magnet.trim() || add.isPending}>Add</button>
      <button type="button" className="btn focusable" disabled={add.isPending} onClick={() => file.current?.click()}>Choose a .torrent file</button>
      <input ref={file} type="file" accept=".torrent" hidden onChange={(e) => {
        const f = e.target.files?.[0];
        e.target.value = '';
        if (f) void readFile(f).then((torrent) => add.mutate({ torrent }));
      }} />
    </form>
  );
}

function Limits({ down, up }: { down: number; up: number }) {
  const [v, setV] = useState({ down: down ? String(down) : '', up: up ? String(up) : '' });
  const save = useAct((b: { downKbps: number; upKbps: number }) => api.put('/admin/torrent-limits', b), KEY, 'Limits set until SchroDrive restarts.');
  return (
    <form className="ad-form" onSubmit={(e) => { e.preventDefault(); save.mutate({ downKbps: Number(v.down) || 0, upKbps: Number(v.up) || 0 }); }}>
      <Field label="Download (kB/s)"><input className="ad-input" inputMode="numeric" placeholder="No limit" value={v.down} onChange={(e) => setV({ ...v, down: e.target.value })} /></Field>
      <Field label="Upload (kB/s)"><input className="ad-input" inputMode="numeric" placeholder="No limit" value={v.up} onChange={(e) => setV({ ...v, up: e.target.value })} /></Field>
      <div className="ad-form-actions"><button type="submit" className="btn focusable" disabled={save.isPending}>Set</button></div>
    </form>
  );
}

function Remove({ torrent: t, onClose, onRemove }: { torrent: Torrent; onClose: () => void; onRemove: (files: boolean, keepOwing: boolean) => void }) {
  const owes = t.need !== null && t.finished && !t.needMet;
  return (
    <Modal
      title="Remove this torrent?"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          {owes && <button type="button" className="btn btn-primary focusable" onClick={() => onRemove(false, true)}>Remove when it’s done</button>}
          {t.finished && <button type="button" className="btn focusable" onClick={() => onRemove(false, false)}>Remove, keep files</button>}
          <button type="button" className="btn btn-danger focusable" onClick={() => onRemove(true, false)}>Remove and delete files</button>
        </>
      }
    >
      <div className="ad-confirm-body">
        <p>{t.name}</p>
        {owes && <p className="ad-warn">Its tracker still wants it seeded. Removing it now can count against your account.</p>}
      </div>
    </Modal>
  );
}

function Rules({ tracker: t, onClose }: { tracker: Tracker; onClose: () => void }) {
  const [f, setF] = useState({ name: t.name, ratio: String(t.ratio ?? ''), hours: t.minutes ? hours(t.minutes) : '', keep: String(t.keepRatio ?? ''), up: '', down: '' });
  const [both, setBoth] = useState(t.both);
  const save = useAct((b: object) => api.put(`/admin/torrent-trackers/${encodeURIComponent(t.host)}`, b), KEY, 'Saved.');
  const n = (s: string) => (s.trim() === '' || !Number.isFinite(Number(s)) ? null : Number(s));
  const field = (k: keyof typeof f, label: string, placeholder: string) => (
    <Field label={label}><input className="ad-input" inputMode={k === 'name' ? 'text' : 'decimal'} placeholder={placeholder} value={f[k]} onChange={(e) => setF({ ...f, [k]: e.target.value })} /></Field>
  );
  const h = n(f.hours);
  const [up, down] = [n(f.up), n(f.down)];
  return (
    <Modal
      side
      title={t.host}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button
            type="button"
            className="btn btn-primary focusable"
            disabled={save.isPending}
            onClick={() => save.mutate({ name: f.name, ratio: n(f.ratio), minutes: h === null ? null : h * 60, both, keepRatio: n(f.keep), siteUp: up === null ? null : up * 1e9, siteDown: down === null ? null : down * 1e9 }, { onSuccess: onClose })}
          >
            Save
          </button>
        </>
      }
    >
      <div className="ad-form">
        <p className="ad-muted">From the tracker’s rules. Torrents seed until they are met. If this tracker is also set up under Requests with rules of its own, those replace these at the next download.</p>
        {field('name', 'Name', '')}
        {field('ratio', 'Ratio for each torrent', 'None')}
        {field('hours', 'Hours to seed each torrent', 'None')}
        <label className="ad-check"><input type="checkbox" checked={both} onChange={(e) => setBoth(e.target.checked)} /> Both are needed (otherwise either is enough)</label>
        {field('keep', 'Overall ratio to stay above', 'None')}
        {field('up', 'Uploaded on the site now (GB)', 'Leave as it is')}
        {field('down', 'Downloaded on the site now (GB)', 'Leave as it is')}
      </div>
    </Modal>
  );
}
