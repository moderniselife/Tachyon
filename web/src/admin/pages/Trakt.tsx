import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage, useAct } from '../api';
import { Card, Field, PageHeader, Pill, Toggle } from '../ui';

interface Config {
  enabled: boolean;
  clientId: string;
  hasSecret: boolean;
}

export default function Trakt() {
  usePageTitle('Trakt');
  const cfg = useQuery({ queryKey: ['admin', 'trakt'], queryFn: ({ signal }) => api.get<Config>('/admin/trakt/config', undefined, signal) });
  const [enabled, setEnabled] = useState(false);
  const [clientId, setClientId] = useState('');
  const [secret, setSecret] = useState('');
  const [test, setTest] = useState<{ ok: boolean; error?: string } | null>(null);
  useEffect(() => {
    if (cfg.data) {
      setEnabled(cfg.data.enabled);
      setClientId(cfg.data.clientId);
    }
  }, [cfg.data]);
  const save = useAct((b: Record<string, unknown>) => api.put<Config>('/admin/trakt/config', b), [['admin', 'trakt'], ['trakt']], 'Trakt settings saved.');
  const body = () => ({ enabled, clientId, ...(secret ? { clientSecret: secret } : {}) });
  return (
    <>
      <PageHeader title="Trakt" subtitle="Let each profile link its Trakt account to scrobble what it watches and sync watched history and the watchlist. Create a free API app at trakt.tv/oauth/applications; nothing works until its client ID and secret are set here." />
      <Card title="Trakt API app">
        <form
          className="ad-form"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate(body(), { onSuccess: () => setSecret('') });
          }}
        >
          <Toggle checked={enabled} onChange={setEnabled} label="Allow Trakt" description="Profiles link their own accounts in Settings. Linking uses a code, so the app needs no redirect address (use urn:ietf:wg:oauth:2.0:oob)." />
          <Field label="Client ID">
            <input className="ad-input" value={clientId} onChange={(e) => setClientId(e.target.value)} autoComplete="off" />
          </Field>
          <Field label="Client secret" hint={cfg.data?.hasSecret ? 'A secret is saved. Leave blank to keep it.' : 'Shown on the app’s page at trakt.tv'}>
            <input className="ad-input" type="password" autoComplete="off" value={secret} onChange={(e) => setSecret(e.target.value)} />
          </Field>
          <div className="ad-form-actions">
            <button type="submit" className="btn btn-primary focusable" disabled={save.isPending}>Save</button>
            <button
              type="button"
              className="btn focusable"
              onClick={() => {
                setTest(null);
                api.post<{ ok: boolean; error?: string }>('/admin/trakt/test', body()).then(setTest, (e) => setTest({ ok: false, error: errorMessage(e) }));
              }}
            >
              Test
            </button>
            {test && (test.ok ? <Pill tone="ok">Trakt accepts this client ID</Pill> : <Pill tone="bad">{test.error ?? 'Failed'}</Pill>)}
          </div>
        </form>
      </Card>
    </>
  );
}
