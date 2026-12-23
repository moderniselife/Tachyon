import { useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { errorMessage, useAct } from '../api';
import { useToast } from '../toast';
import { Card, Field, Modal, Pill, useConfirm } from '../ui';

export interface Vpn {
  state: 'off' | 'connecting' | 'connected' | 'failing';
  from: 'saved' | 'environment' | null;
  kind: string | null;
  server: string | null;
  dns: string[];
  error: string | null;
}

export interface Leaks {
  hidden: boolean;
  inside: { address: string; dnsSeenAs: string[] };
  outside: { address: string | null };
}

const KEYS = [['admin', 'torrent-vpn'], ['admin', 'torrents']];
const KIND: Record<string, string> = { wireguard: 'WireGuard', openvpn: 'OpenVPN', proxy: 'SOCKS5 proxy' };
const STATE = {
  off: { text: 'Off', tone: 'muted' },
  connecting: { text: 'Connecting', tone: 'warn' },
  connected: { text: 'Connected', tone: 'ok' },
  failing: { text: 'Not working, torrents are stopped', tone: 'bad' },
} as const;

export function describe(v: Vpn): string {
  if (v.error) return `${v.error.replace(/\.$/, '')}.`;
  if (v.state === 'off') return 'Torrents use your normal connection, where others can see your address.';
  const through = `${KIND[v.kind ?? ''] ?? 'VPN'}${v.server ? ` through ${v.server}` : ''}.`;
  return `${through}${v.dns.length ? ` Names are only looked up by ${v.dns.join(', ')}.` : ''} If it drops, torrents stop.`;
}

/** The leak check in words. */
export function leaks(l: Leaks): string {
  const dns = l.inside.dnsSeenAs.length ? ` Name lookups come from ${l.inside.dnsSeenAs.join(', ')}.` : '';
  return l.hidden
    ? `Hidden. Torrents are seen as ${l.inside.address}, and you as ${l.outside.address ?? 'an address that couldn’t be found'}.${dns}`
    : `Not hidden. Torrents are seen with your own address, ${l.inside.address}.${dns}`;
}

const isOpenVpn = (config: string) => config.trim() !== '' && !/^\s*\[interface\]/im.test(config);

export default function TorrentVpn() {
  const q = useQuery({ queryKey: KEYS[0], queryFn: ({ signal }) => api.get<{ vpn: Vpn }>('/admin/torrent-vpn', undefined, signal), refetchInterval: 10_000, retry: false });
  const [editing, setEditing] = useState(false);
  const [result, setResult] = useState<Leaks | null>(null);
  const confirm = useConfirm();
  const check = useAct(() => api.post<Leaks>('/admin/torrent-vpn/check'), []);
  const drop = useAct(() => api.del('/admin/torrent-vpn'), KEYS, 'Torrents use your normal connection.');
  const v = q.data?.vpn;
  if (!v) return q.isError ? <Card title="VPN or proxy"><p className="ad-muted">{errorMessage(q.error)}</p></Card> : null;
  return (
    <Card title={<>VPN or proxy <Pill tone={STATE[v.state].tone}>{STATE[v.state].text}</Pill></>}>
      <p className="ad-muted">{describe(v)}</p>
      {result && <p className={result.hidden ? 'ad-muted' : 'ad-err'} role="status">{leaks(result)}</p>}
      <div className="ad-form-actions">
        <button type="button" className="btn focusable" onClick={() => setEditing(true)}>{v.state === 'off' ? 'Set up' : 'Change'}</button>
        {v.state === 'connected' && <button type="button" className="btn focusable" disabled={check.isPending} onClick={() => check.mutate(undefined, { onSuccess: setResult })}>{check.isPending ? 'Checking…' : 'Check for leaks'}</button>}
        {v.from === 'saved' && (
          <button
            type="button"
            className="btn focusable"
            disabled={drop.isPending}
            onClick={() => void confirm({ title: 'Stop using it?', body: 'Torrents will use your normal connection, where others can see your address.', confirmLabel: 'Stop using it', danger: true }).then((yes) => { if (yes) { setResult(null); drop.mutate(undefined); } })}
          >
            Stop using it
          </button>
        )}
      </div>
      {editing && <SetUp onClose={() => { setResult(null); setEditing(false); }} />}
    </Card>
  );
}

function SetUp({ onClose }: { onClose: () => void }) {
  const [f, setF] = useState({ config: '', username: '', password: '', proxy: '' });
  const [failed, setFailed] = useState<string | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const toast = useToast();
  const save = useAct((b: typeof f) => api.put<Vpn>('/admin/torrent-vpn', b), KEYS);
  const go = () => {
    setFailed(null);
    save.mutate(f, {
      onSuccess: (v) => {
        if (v.state === 'failing') { setFailed(`Saved, but it doesn’t connect: ${v.error ?? ''} Torrents wait until it does.`); return; }
        toast.success(v.state === 'connected' ? 'Connected. Torrents go through it now.' : 'Saved.');
        onClose();
      },
      onError: (e) => setFailed(errorMessage(e)),
    });
  };
  const text = (k: 'username' | 'password' | 'proxy', label: string, placeholder = '', hint = '') => (
    <Field label={label} hint={hint || undefined}>
      <input className="ad-input" type={k === 'password' ? 'password' : 'text'} autoComplete="off" placeholder={placeholder} value={f[k]} onChange={(e) => setF({ ...f, [k]: e.target.value })} />
    </Field>
  );
  return (
    <Modal
      title="VPN or proxy for torrents"
      onClose={onClose}
      onSubmit={(e) => { e.preventDefault(); go(); }}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Close</button>
          <button type="submit" className="btn btn-primary focusable" disabled={save.isPending || (!f.config.trim() && !f.proxy.trim())}>{save.isPending ? 'Connecting…' : 'Save and connect'}</button>
        </>
      }
    >
      <div className="ad-form">
        <p className="ad-muted">Get a WireGuard (.conf) or OpenVPN (.ovpn) file from your provider’s site. Only torrents go through it.</p>
        <Field label="VPN file">
          <textarea className="ad-input ad-textarea focusable" rows={7} spellCheck={false} placeholder="[Interface]…" value={f.config} onChange={(e) => setF({ ...f, config: e.target.value })} />
        </Field>
        <button type="button" className="btn btn-sm focusable" onClick={() => file.current?.click()}>Choose a file</button>
        <input ref={file} type="file" accept=".conf,.ovpn" hidden onChange={(e) => {
          const x = e.target.files?.[0];
          e.target.value = '';
          if (x) void x.text().then((config) => setF((o) => ({ ...o, config })));
        }} />
        {isOpenVpn(f.config) && <>{text('username', 'OpenVPN username')}{text('password', 'OpenVPN password')}</>}
        {!f.config.trim() && text('proxy', 'Or a SOCKS5 proxy', 'socks5://user:password@host:1080', 'A VPN is better: some torrents find nobody through a proxy.')}
        {failed && <p className="ad-err" role="alert">{failed}</p>}
      </div>
    </Modal>
  );
}
