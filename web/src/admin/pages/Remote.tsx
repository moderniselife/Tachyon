import { useState } from 'react';
import { usePageTitle } from '../../lib/usePageTitle';
import { useCopy } from '../ui';
import { useRemoteCheck, useRemoteInfo, useRemoteNonce, useSettings } from '../api';
import { useToast } from '../toast';
import { probePublicUrl, PROXY_TABS, fmtCap, type ProxyTab } from '../remote';
import { Async, Card, Dot, PageHeader, Pill } from '../ui';
import type { RemoteCheck, RemoteInfo } from '../types';
import { SettingsForm } from './Settings';

function Addresses({ info }: { info: RemoteInfo }) {
  const copy = useCopy();
  const toast = useToast();
  const row = (label: string, url: string | null, hint?: string) => (
    <div key={`${label}-${url ?? ''}`}>
      <dt>{label}</dt>
      <dd>
        {url ? (
          <>
            <span className="ad-mono">{url}</span>{' '}
            <button type="button" className="ad-link focusable" onClick={() => copy(url, () => toast.success('Copied.'), () => toast.error('Could not copy.'))}>Copy</button>
          </>
        ) : (
          <span className="ad-hint">{hint}</span>
        )}
      </dd>
    </div>
  );
  return (
    <Card title="Addresses">
      <dl className="ad-kv">
        {info.lanUrls.map((u) => row(/\/\/(localhost|127\.|\[::1\])/.test(u) ? 'This machine' : 'On your network', u))}
        {row('Public', info.publicUrl, 'Not set. Enter it below once the server is reachable from outside.')}
        <div>
          <dt>Trusted proxies</dt>
          <dd className="ad-mono">{info.trustedProxies.length ? info.trustedProxies.join(', ') : 'none (forwarded addresses are ignored)'}</dd>
        </div>
        <div><dt>Remote bitrate cap</dt><dd>{fmtCap(info.remoteMaxBitrateKbps)}</dd></div>
        <div>
          <dt>This browser</dt>
          <dd>
            <span className="ad-mono">{info.you.ip ?? 'unknown'}</span> <Pill tone={info.you.lan ? 'ok' : 'accent'}>{info.you.lan ? 'local network' : 'remote'}</Pill>
            {info.you.viaTrustedProxy && <> <Pill tone="muted">via trusted proxy</Pill></>}
          </dd>
        </div>
      </dl>
    </Card>
  );
}

function Reachability({ info }: { info: RemoteInfo }) {
  const nonce = useRemoteNonce();
  const check = useRemoteCheck();
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState<(RemoteCheck & { latencyMs?: number }) | null>(null);
  const run = async () => {
    setRunning(true);
    setResult(null);
    try {
      const n = await nonce.mutateAsync(undefined);
      const probe = await probePublicUrl(n);
      const r = await check.mutateAsync({ nonce: n.nonce, ok: probe.ok, error: probe.error });
      setResult({ ...r, latencyMs: probe.latencyMs });
    } catch {
      // the toast already says why
    } finally {
      setRunning(false);
    }
  };
  return (
    <Card title="Reachability test" actions={<button type="button" className="btn btn-sm btn-primary focusable" onClick={() => void run()} disabled={running || !info.publicUrl}>{running ? 'Testing…' : 'Test now'}</button>}>
      <p className="ad-note">
        This browser asks <span className="ad-mono">{info.publicUrl ?? 'your public URL'}{info.healthPath}</span> for a one-time code the server just made up. If the code comes back and the server saw the request arrive,
        the address really leads here. For a definitive answer run it from a phone on mobile data.
      </p>
      {!info.publicUrl && <p className="ad-hint">Set the public URL below first.</p>}
      {result && (
        <div className={`ad-result ${result.reachable ? 'is-ok' : 'is-bad'}`} role="status">
          <Dot tone={result.reachable ? 'ok' : 'bad'} /> <strong>{result.reachable ? 'Reachable' : 'Not reachable'}</strong>
          {result.latencyMs != null && result.reachable && <span className="ad-hint"> · {result.latencyMs} ms</span>}
          <p>{result.message}</p>
          {result.browserError && <p className="ad-hint">Browser said: {result.browserError}</p>}
          {result.note && <p className="ad-hint">{result.note}</p>}
        </div>
      )}
    </Card>
  );
}

function Guidance({ info }: { info: RemoteInfo }) {
  const [tab, setTab] = useState<ProxyTab>('caddy');
  const copy = useCopy();
  const toast = useToast();
  const text = info.snippets[tab];
  return (
    <Card title="Put it behind HTTPS" actions={<button type="button" className="btn btn-sm focusable" onClick={() => copy(text, () => toast.success('Copied.'), () => toast.error('Could not copy.'))}>Copy</button>}>
      <p className="ad-note">
        Do not expose the plain port to the internet. Use a reverse proxy (or Tailscale) for HTTPS, and add the proxy&apos;s address to <span className="ad-mono">trusted_proxies</span> in tachyon.toml so people&apos;s real addresses are used for sign-in limits and the remote bitrate cap.
        Streaming needs WebSocket upgrades, <span className="ad-mono">Range</span> headers passed through and response buffering off; the snippets below do all three.
      </p>
      <div role="tablist" aria-label="Reverse proxy" className="ad-tabs">
        {PROXY_TABS.map((t) => (
          <button key={t.id} type="button" role="tab" aria-selected={tab === t.id} className={`ad-tab focusable ${tab === t.id ? 'is-on' : ''}`} onClick={() => setTab(t.id)}>{t.label}</button>
        ))}
      </div>
      <pre className="ad-code" aria-label={`${tab} configuration`}><code>{text}</code></pre>
    </Card>
  );
}

export default function Remote() {
  usePageTitle('Remote access');
  const q = useRemoteInfo();
  const settings = useSettings();
  return (
    <>
      <PageHeader title="Remote access" subtitle="Reach your server from outside your home, safely." />
      <Async q={q}>
        {(info) => (
          <div className="ad-stack">
            {info.warnings.length > 0 && (
              <ul className="ad-warnings" aria-label="Things to look at">
                {info.warnings.map((w) => <li key={w.text} className={`is-${w.level}`}>{w.text}</li>)}
              </ul>
            )}
            <Addresses info={info} />
            {settings.data && (
              <SettingsForm data={settings.data} groups={['remote']} title="Settings">
                <p className="ad-hint">The public URL is used in invite links. The bitrate cap applies to anyone outside your local network (10.x, 172.16-31.x, 192.168.x, loopback, IPv6 unique-local). <span className="ad-mono">trusted_proxies</span> is set in tachyon.toml.</p>
              </SettingsForm>
            )}
            <Reachability info={info} />
            <Guidance info={info} />
          </div>
        )}
      </Async>
    </>
  );
}
