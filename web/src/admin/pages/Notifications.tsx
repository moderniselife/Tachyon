import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { checkTemplate } from '../../lib/requestFlow';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct } from '../api';
import { Async, Card, Field, PageHeader, Pill, Toggle } from '../ui';

interface Kind { kind: string; label: string; audience: string }
interface NotifyConfig {
  appUrl: string;
  smtp: { enabled: boolean; host: string; port: number; user: string; hasPassword: boolean; from: string; security: 'starttls' | 'tls' | 'none' };
  discord: { enabled: boolean; hasUrl: boolean; username: string; types: string[] };
  webhook: { enabled: boolean; url: string; hasAuthHeader: boolean; template: string; types: string[] };
  kinds: Kind[];
}

type Result = { ok: boolean; error?: string } | null;

function TestButton({ channel, body, to }: { channel: 'email' | 'discord' | 'webhook'; body: () => Record<string, unknown>; to?: string }) {
  const [res, setRes] = useState<Result>(null);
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
            .post<NonNullable<Result>>('/admin/notifications/test', { ...body(), channel, ...(to ? { to } : {}) })
            .then(setRes, (e) => setRes({ ok: false, error: errorMessage(e) }))
            .finally(() => setBusy(false));
        }}
      >
        {busy ? 'Sending…' : 'Send a test'}
      </button>
      {res && (res.ok ? <Pill tone="ok">Sent</Pill> : <Pill tone="bad">{res.error ?? 'Failed'}</Pill>)}
    </>
  );
}

/** Which event types a channel gets; none ticked means all of them. */
function Types({ kinds, value, onChange }: { kinds: Kind[]; value: string[]; onChange: (v: string[]) => void }) {
  return (
    <fieldset className="ad-fieldset">
      <legend>Send these (none ticked sends every request and issue event; playback and search or download progress events are only sent when ticked)</legend>
      <div className="ad-checks">
        {kinds.map((k) => (
          <label key={k.kind} className="ad-check">
            <input type="checkbox" checked={value.includes(k.kind)} onChange={(e) => onChange(e.target.checked ? [...value, k.kind] : value.filter((x) => x !== k.kind))} />
            <span>{k.label}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

const VARS = 'notification_type, event, subject, message, image, link, media_type, media_tmdbid, media_title, request_id, requestedBy_username, channel_message, decline_reason, issue_id, issue_type, reportedBy_username, comment_message';

export default function Notifications() {
  usePageTitle('Notifications');
  const cfg = useQuery({ queryKey: ['admin', 'notifications'], queryFn: ({ signal }) => api.get<NotifyConfig>('/admin/notifications/config', undefined, signal) });
  const [appUrl, setAppUrl] = useState('');
  const [smtp, setSmtp] = useState({ enabled: false, host: '', port: '587', user: '', password: '', from: '', security: 'starttls' as 'starttls' | 'tls' | 'none' });
  const [dc, setDc] = useState({ enabled: false, url: '', username: '', types: [] as string[] });
  const [wh, setWh] = useState({ enabled: false, url: '', authHeader: '', template: '', types: [] as string[] });
  const [testTo, setTestTo] = useState('');
  useEffect(() => {
    const d = cfg.data;
    if (!d) return;
    setAppUrl(d.appUrl);
    setSmtp({ enabled: d.smtp.enabled, host: d.smtp.host, port: String(d.smtp.port || 587), user: d.smtp.user, password: '', from: d.smtp.from, security: d.smtp.security || 'starttls' });
    setDc({ enabled: d.discord.enabled, url: '', username: d.discord.username, types: d.discord.types });
    setWh({ enabled: d.webhook.enabled, url: d.webhook.url, authHeader: '', template: d.webhook.template, types: d.webhook.types });
  }, [cfg.data]);
  const save = useAct((b: Record<string, unknown>) => api.put<NotifyConfig>('/admin/notifications/config', b), [['admin', 'notifications']], 'Notification settings saved.');
  const templateError = wh.template ? checkTemplate(wh.template) : null;
  const body = () => ({
    appUrl,
    smtp: { enabled: smtp.enabled, host: smtp.host, port: Number(smtp.port) || 587, user: smtp.user, from: smtp.from, security: smtp.security, ...(smtp.password ? { password: smtp.password } : {}) },
    discord: { enabled: dc.enabled, username: dc.username, types: dc.types, ...(dc.url ? { url: dc.url } : {}) },
    webhook: { enabled: wh.enabled, url: wh.url, template: wh.template, types: wh.types, ...(wh.authHeader ? { authHeader: wh.authHeader } : {}) },
  });
  const kinds = cfg.data?.kinds ?? [];
  return (
    <>
      <PageHeader title="Notifications" subtitle="Tell people when their requests are approved, declined or ready, and tell admins about new requests and reported issues. Everyone also gets the bell in the app; this page adds email, Discord and a webhook." />
      <Async q={cfg}>
        {() => (
          <form
            className="ad-form"
            onSubmit={(e) => {
              e.preventDefault();
              if (templateError) return;
              save.mutate(body(), { onSuccess: () => { setSmtp((s) => ({ ...s, password: '' })); setDc((s) => ({ ...s, url: '' })); setWh((s) => ({ ...s, authHeader: '' })); } });
            }}
          >
            <Card title="General">
              <Field label="Address of the web app" hint="Used for links in email, Discord and webhook messages, for example https://tachyon.example.com">
                <input className="ad-input" type="url" value={appUrl} onChange={(e) => setAppUrl(e.target.value)} placeholder="https://" />
              </Field>
            </Card>
            <Card title="Email">
              <Toggle checked={smtp.enabled} onChange={(v) => setSmtp({ ...smtp, enabled: v })} label="Send email" description="People add their own address under Settings → Notifications." />
              <Field label="Mail server"><input className="ad-input" value={smtp.host} onChange={(e) => setSmtp({ ...smtp, host: e.target.value })} placeholder="smtp.example.com" /></Field>
              <Field label="Port"><input className="ad-input" inputMode="numeric" value={smtp.port} onChange={(e) => setSmtp({ ...smtp, port: e.target.value })} /></Field>
              <Field label="Security">
                <select className="ad-input" value={smtp.security} onChange={(e) => setSmtp({ ...smtp, security: e.target.value as typeof smtp.security })}>
                  <option value="starttls">STARTTLS (usually port 587)</option>
                  <option value="tls">TLS (usually port 465)</option>
                  <option value="none">None (only on a trusted network)</option>
                </select>
              </Field>
              <Field label="Username"><input className="ad-input" autoComplete="off" value={smtp.user} onChange={(e) => setSmtp({ ...smtp, user: e.target.value })} /></Field>
              <Field label="Password" hint={cfg.data?.smtp.hasPassword ? 'A password is saved. Leave blank to keep it.' : undefined}>
                <input className="ad-input" type="password" autoComplete="new-password" value={smtp.password} onChange={(e) => setSmtp({ ...smtp, password: e.target.value })} />
              </Field>
              <Field label="From address"><input className="ad-input" type="email" value={smtp.from} onChange={(e) => setSmtp({ ...smtp, from: e.target.value })} placeholder="tachyon@example.com" /></Field>
              <div className="ad-form-actions">
                <input className="ad-input" type="email" aria-label="Send the test to" value={testTo} onChange={(e) => setTestTo(e.target.value)} placeholder="Send the test to…" />
                <TestButton channel="email" body={body} to={testTo.trim() || undefined} />
              </div>
            </Card>
            <Card title="Discord">
              <Toggle checked={dc.enabled} onChange={(v) => setDc({ ...dc, enabled: v })} label="Post to a Discord channel" />
              <Field label="Webhook URL" hint={cfg.data?.discord.hasUrl ? 'A URL is saved. Leave blank to keep it.' : 'Channel settings → Integrations → Webhooks'}>
                <input className="ad-input" type="password" autoComplete="off" value={dc.url} onChange={(e) => setDc({ ...dc, url: e.target.value })} />
              </Field>
              <Field label="Bot name" hint="Optional."><input className="ad-input" value={dc.username} onChange={(e) => setDc({ ...dc, username: e.target.value })} placeholder="Tachyon" /></Field>
              <Types kinds={kinds} value={dc.types} onChange={(types) => setDc({ ...dc, types })} />
              <div className="ad-form-actions"><TestButton channel="discord" body={body} /></div>
            </Card>
            <Card title="Webhook">
              <Toggle checked={wh.enabled} onChange={(v) => setWh({ ...wh, enabled: v })} label="Send a JSON webhook" />
              <Field label="URL"><input className="ad-input" type="url" value={wh.url} onChange={(e) => setWh({ ...wh, url: e.target.value })} placeholder="https://" /></Field>
              <Field label="Authorization header" hint={cfg.data?.webhook.hasAuthHeader ? 'A header is saved. Leave blank to keep it.' : 'Optional, for example Bearer abc123'}>
                <input className="ad-input" type="password" autoComplete="off" value={wh.authHeader} onChange={(e) => setWh({ ...wh, authHeader: e.target.value })} />
              </Field>
              <Field label="JSON payload" error={templateError ? `Not valid JSON once filled in: ${templateError}` : null} hint={`Variables: ${VARS}. Write them as "{{subject}}"; {{media}}, {{request}} and {{issue}} stand for their own names, to use as keys.`}>
                <textarea className="ad-input ad-mono" rows={12} spellCheck={false} value={wh.template} onChange={(e) => setWh({ ...wh, template: e.target.value })} />
              </Field>
              <Types kinds={kinds} value={wh.types} onChange={(types) => setWh({ ...wh, types })} />
              <div className="ad-form-actions"><TestButton channel="webhook" body={body} /></div>
            </Card>
            <div className="ad-form-actions">
              <button type="submit" className="btn btn-primary focusable" disabled={save.isPending || !!templateError}>{save.isPending ? 'Saving…' : 'Save'}</button>
            </div>
          </form>
        )}
      </Async>
    </>
  );
}
