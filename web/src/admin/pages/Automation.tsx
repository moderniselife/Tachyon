import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAct } from '../api';
import { curlExample, haAutomationYaml, haSensorYaml, type AutomationToken, type NewAutomationToken } from '../automation';
import { fmtRelative } from '../format';
import { useToast } from '../toast';
import { Async, Card, Empty, Field, PageHeader, useConfirm, useCopy } from '../ui';

const KEY = ['admin', 'automation-tokens'];

function Code({ text, label }: { text: string; label: string }) {
  const copy = useCopy();
  const toast = useToast();
  return (
    <div className="ad-codebox">
      <pre className="ad-code">{text}</pre>
      <button type="button" className="btn focusable" onClick={() => copy(text, () => toast.success('Copied.'), () => toast.error('Could not copy. Select it and copy by hand.'))}>
        {label}
      </button>
    </div>
  );
}

export default function Automation() {
  usePageTitle('Automation');
  const list = useQuery({ queryKey: KEY, queryFn: ({ signal }) => api.get<{ tokens: AutomationToken[] }>('/admin/automation/tokens', undefined, signal) });
  const confirm = useConfirm();
  const [name, setName] = useState('');
  const [fresh, setFresh] = useState<NewAutomationToken | null>(null);
  const make = useAct((n: string) => api.post<NewAutomationToken>('/admin/automation/tokens', { name: n }), [KEY], 'Token made.');
  const revoke = useAct((id: string) => api.del(`/admin/automation/tokens/${id}`), [KEY], 'Token revoked.');
  const origin = window.location.origin;
  return (
    <>
      <PageHeader
        title="Automation"
        subtitle="Let Home Assistant, Homebridge or a script see what is playing (playing, paused, stopped and the title) to dim lights or start a scene. A token can only look at what is playing: it can't browse, play, change or sign in."
      />
      <Card title="Make a token">
        <form
          className="ad-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (!name.trim()) return;
            make.mutate(name.trim(), { onSuccess: (t) => { setFresh(t); setName(''); } });
          }}
        >
          <Field label="Name" hint="What it is for, for example Home Assistant.">
            <input className="ad-input" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} placeholder="Home Assistant" />
          </Field>
          <div className="ad-form-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={make.isPending || !name.trim()}>Make a token</button>
          </div>
        </form>
        {fresh && (
          <div role="status" className="ad-callout">
            <strong>Copy it now: it is shown only this once.</strong>
            <Code text={fresh.token} label="Copy the token" />
            <p>Try it:</p>
            <Code text={curlExample(origin, fresh.token)} label="Copy" />
            <p>Home Assistant sensor (add to configuration.yaml):</p>
            <Code text={haSensorYaml(origin, fresh.token)} label="Copy" />
            <p>Then an automation that dims the lights while something plays:</p>
            <Code text={haAutomationYaml()} label="Copy" />
            <button type="button" className="btn focusable" onClick={() => setFresh(null)}>I have copied it</button>
          </div>
        )}
      </Card>
      <Card title="Tokens">
        <Async q={list}>
          {(d) =>
            d.tokens.length === 0 ? (
              <Empty>No tokens yet.</Empty>
            ) : (
              <ul className="ad-token-list">
                {d.tokens.map((t) => (
                  <li key={t.id} className="ad-token-row">
                    <div>
                      <strong>{t.name}</strong>
                      <div className="ad-muted">
                        Ends in {t.hint} · made {fmtRelative(t.createdAt)} · {t.lastUsedAt ? `last used ${fmtRelative(t.lastUsedAt)}` : 'never used'}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="btn btn-danger focusable"
                      disabled={revoke.isPending}
                      onClick={async () => {
                        const ok = await confirm({ title: `Revoke ${t.name}?`, body: 'Whatever uses it stops working at once.', confirmLabel: 'Revoke', danger: true });
                        if (ok) revoke.mutate(t.id);
                      }}
                    >
                      Revoke
                    </button>
                  </li>
                ))}
              </ul>
            )
          }
        </Async>
      </Card>
      <Card title="Live events and webhooks">
        <p>
          <code>GET /api/v1/automation/events</code> is a live stream (server-sent events) of <code>play.start</code>, <code>play.pause</code>, <code>play.resume</code>, <code>play.stop</code> and <code>play.progress</code>.
          To get the same events as webhook calls, tick the playback types under Notifications → Webhook.
        </p>
      </Card>
    </>
  );
}
