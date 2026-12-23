import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { useAct } from '../api';
import { Async, Card, Field, PageHeader, Pill, Toggle } from '../ui';

interface CustomList { name: string; url: string }

interface Options {
  enabled: boolean;
  services: string[];
  custom: CustomList[];
  onHome: boolean;
  regions: string[];
  autoRequest: boolean;
  autoRequestAllCountries: boolean;
}

interface Status {
  options: Options;
  region: string;
  services: { key: string; name: string }[];
  countries: { code: string; name: string }[];
  charts: { id: string; region?: string; name: string; kind: string; count: number; week?: string | null }[];
  errors: string[];
  updatedAt?: string | null;
  building: boolean;
}

const KEY = ['admin', 'charts'];

export default function ChartsAdmin() {
  usePageTitle('Top 10 charts');
  const q = useQuery({
    queryKey: KEY,
    queryFn: ({ signal }) => api.get<Status>('/admin/charts', undefined, signal),
    refetchInterval: (query) => (query.state.data?.building ? 3000 : false),
  });
  const save = useAct((o: Partial<Options>) => api.put('/admin/charts', o), [KEY, ['charts'], ['home']], 'Saved: the charts are being rebuilt.');
  const refresh = useAct(() => api.post('/admin/charts/refresh'), [KEY, ['charts'], ['home']], 'Charts rebuilt.');
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  return (
    <>
      <PageHeader
        title="Top 10 charts"
        subtitle="What's hot on the streaming services, on Home and at the top of Collections. Titles you already have open straight away; the rest can be requested, with their trailer a tap away."
      />
      <Async q={q}>
        {(d) => {
          const chosen = d.options.services;
          const all = chosen.length === 0;
          const toggle = (key: string, on: boolean) => {
            const base = all ? d.services.map((s) => s.key) : chosen;
            const next = on ? [...base, key] : base.filter((k) => k !== key);
            save.mutate({ services: next.length === d.services.length ? [] : next });
          };
          return (
            <>
              <Card title="Options">
                <Toggle checked={d.options.enabled} onChange={(v) => save.mutate({ enabled: v })} label="Show charts" />
                <Toggle checked={d.options.onHome} onChange={(v) => save.mutate({ onHome: v })} label="Also on Home" description="Under Continue watching. They're always at the top of Collections." />
                <Toggle
                  checked={d.options.autoRequest}
                  onChange={(v) => save.mutate({ autoRequest: v })}
                  label="Request what the Top 10s have and the library doesn't"
                  description="Approved straight away in the server owner's name; a show gets its latest season. Up to 30 each time the charts refresh. Anything someone already asked for, or you declined, is left alone. Needs Tachyon's own requests (not Seerr)."
                />
                {d.options.autoRequest && (
                  <Toggle
                    checked={d.options.autoRequestAllCountries}
                    onChange={(v) => save.mutate({ autoRequestAllCountries: v })}
                    label="From every country's Top 10s"
                    description={`Off: only ${d.region}'s.`}
                  />
                )}
                <p className="ad-muted">
                  The server's country is {d.region} (Settings › Metadata). Netflix publishes its official weekly Top 10; for the others Tachyon ranks what's newest and most popular on that service in your country, from TMDB.
                </p>
              </Card>
              <Card title="Countries">
                <p className="ad-muted">Each country gets its own charts; people pick one in New & Hot. {d.region} is always built: it's the server's country.</p>
                {d.countries.map((c) => {
                  const home = c.code === d.region;
                  const on = home || d.options.regions.includes(c.code);
                  return (
                    <Toggle
                      key={c.code}
                      checked={on}
                      disabled={home || save.isPending}
                      onChange={(v) => save.mutate({ regions: v ? [...d.options.regions, c.code] : d.options.regions.filter((r) => r !== c.code) })}
                      label={home ? `${c.name} (this server)` : c.name}
                    />
                  );
                })}
              </Card>
              <Card title="Services">
                {d.services.map((s) => (
                  <Toggle key={s.key} checked={all || chosen.includes(s.key)} onChange={(v) => toggle(s.key, v)} label={s.name} />
                ))}
              </Card>
              <Card title="Your own lists">
                <p className="ad-muted">Add MDBList or Trakt lists, like the ones Kometa builds for Plex. Public lists only; Trakt lists need Trakt set up.</p>
                {d.options.custom.length > 0 && (
                  <ul className="ad-lines">
                    {d.options.custom.map((c, i) => (
                      <li key={`${c.url}-${i}`}>
                        <span><b>{c.name}</b> <span className="ad-muted">{c.url}</span></span>
                        <button type="button" className="btn btn-sm focusable" onClick={() => save.mutate({ custom: d.options.custom.filter((_, j) => j !== i) })}>Remove</button>
                      </li>
                    ))}
                  </ul>
                )}
                <form
                  className="ad-form"
                  onSubmit={(e) => {
                    e.preventDefault();
                    save.mutate({ custom: [...d.options.custom, { name: name.trim(), url: url.trim() }] }, { onSuccess: () => { setName(''); setUrl(''); } });
                  }}
                >
                  <Field label="Name" hint="As it shows in the apps, e.g. Trending this week.">
                    <input className="ad-input focusable" value={name} onChange={(e) => setName(e.target.value)} />
                  </Field>
                  <Field label="List address" hint="https://mdblist.com/lists/… or https://trakt.tv/users/…/lists/…">
                    <input className="ad-input focusable" value={url} onChange={(e) => setUrl(e.target.value)} inputMode="url" />
                  </Field>
                  <div className="ad-form-actions">
                    <button type="submit" className="btn btn-primary focusable" disabled={!name.trim() || !url.trim() || save.isPending}>Add list</button>
                  </div>
                </form>
              </Card>
              <Card title="Built now">
                {d.building && <p><Pill tone="warn">Building…</Pill></p>}
                {d.errors.map((e) => <p key={e}><Pill tone="warn">{e}</Pill></p>)}
                {d.charts.length === 0 ? <p className="ad-muted">No charts yet.</p> : (
                  <ul className="ad-lines">{d.charts.map((c) => <li key={c.id}><span>{c.name}</span><strong>{c.count} titles{c.week ? `, week of ${c.week}` : ''}</strong></li>)}</ul>
                )}
                {d.updatedAt && <p className="ad-muted">Built {new Date(d.updatedAt).toLocaleString()}; rebuilt every 6 hours.</p>}
                <div className="ad-form-actions">
                  <button type="button" className="btn focusable" disabled={refresh.isPending || d.building} onClick={() => refresh.mutate()}>{refresh.isPending ? 'Rebuilding…' : 'Rebuild now'}</button>
                </div>
              </Card>
            </>
          );
        }}
      </Async>
    </>
  );
}
