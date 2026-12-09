import { useState } from 'react';
import { Card, Check, Empty, Field, Modal, Pill, Stat } from '../ui';
import { useImportReport, useImportSyndicate, useImportTunarr } from '../channelsApi';
import { groupByChannel, importCounts, MATCH_BY, reportItemText, type ImportReport, type ReportItem, type SyndicateSummary, type TunarrSummary } from '../channels';
import '../channels.css';

type Tab = 'matched' | 'friend' | 'unmatched';

function Group({ label, items, showBy }: { label: string; items: ReportItem[]; showBy?: boolean }) {
  return (
    <details className="ch-report-group">
      <summary><span>{label}</span><span className="ad-muted">{items.length.toLocaleString('en-US')}</span></summary>
      <ul>
        {items.slice(0, 200).map((it, i) => (
          <li key={i}>
            {reportItemText(it)}
            {showBy && it.by && <span className="ad-muted"> · by {MATCH_BY[it.by] ?? it.by}</span>}
            {it.server && <span className="ad-muted"> · {it.server}</span>}
            {it.note && it.title && <span className="ad-muted"> · {it.note}</span>}
          </li>
        ))}
        {items.length > 200 && <li className="ad-muted">and {(items.length - 200).toLocaleString('en-US')} more</li>}
      </ul>
    </details>
  );
}

/** Counts and the matched, friend-server and unmatched lists of a Tunarr import run. */
export function TunarrReport({ report, summary }: { report: ImportReport; summary?: TunarrSummary }) {
  const [tab, setTab] = useState<Tab>('unmatched');
  const c = importCounts(summary ?? report.summary);
  const lists: Record<Tab, ReportItem[]> = { matched: report.matched ?? [], friend: report.friendServer, unmatched: report.unmatched };
  const tabs: { id: Tab; label: string; n: number }[] = [
    { id: 'matched', label: 'Matched', n: c.matched },
    { id: 'friend', label: 'On a friend’s server', n: c.friendServer },
    { id: 'unmatched', label: 'Not found', n: c.unmatched },
  ];
  return (
    <div className="ad-stack">
      <div className="ch-stats">
        <Stat label="Programmes" value={c.programmes.toLocaleString('en-US')} hint={c.flex ? `plus ${c.flex} flex gaps` : undefined} />
        <Stat label="Matched" value={c.matched.toLocaleString('en-US')} hint={`${c.rate}% of programmes`} tone="ok" />
        <Stat label="Friend server" value={c.friendServer.toLocaleString('en-US')} hint="Kept as remote references" tone="accent" />
        <Stat label="Not found" value={c.unmatched.toLocaleString('en-US')} hint="Air as gaps until they are in your library" tone={c.unmatched ? 'warn' : undefined} />
      </div>
      <div className="ch-report-tabs" role="tablist" aria-label="Import report">
        {tabs.map((t) => (
          <button key={t.id} type="button" role="tab" aria-selected={tab === t.id} className={`ad-tab focusable ${tab === t.id ? 'is-on' : ''}`} onClick={() => setTab(t.id)}>{t.label} ({t.n.toLocaleString('en-US')})</button>
        ))}
      </div>
      {lists[tab].length === 0 ? <Empty>Nothing here.</Empty> : groupByChannel(lists[tab]).map((g) => <Group key={g.key} label={g.label} items={g.items} showBy={tab === 'matched'} />)}
    </div>
  );
}

/** Pull channels and programming from a running Tunarr. */
export function TunarrImport({ onClose }: { onClose: () => void }) {
  const [baseUrl, setBaseUrl] = useState('');
  const [own, setOwn] = useState('');
  const [friends, setFriends] = useState(false);
  const run = useImportTunarr();
  const [summary, setSummary] = useState<TunarrSummary | null>(null);
  const report = useImportReport('tunarr', summary !== null);
  const valid = baseUrl.trim() === '' || /^https?:\/\//i.test(baseUrl.trim());
  return (
    <Modal
      wide
      title="Import from Tunarr"
      onClose={onClose}
      onSubmit={(e) => {
        e.preventDefault();
        if (valid) run.mutate({ baseUrl: baseUrl.trim(), ownServers: own.split(',').map((s) => s.trim()).filter(Boolean), allowFriendServers: friends }, { onSuccess: setSummary });
      }}
      footer={<><button type="button" className="btn focusable" onClick={onClose}>{summary ? 'Done' : 'Cancel'}</button><button type="submit" className="btn btn-primary focusable" disabled={!valid || run.isPending}>{run.isPending ? 'Importing…' : summary ? 'Import again' : 'Run import'}</button></>}
    >
      <p className="ad-muted">Reads every channel’s lineup from Tunarr and matches it to your library, then recreates each channel as a manual channel that repeats the lineup on Tunarr’s clock. Channels you made by hand are left alone, and importing again updates the ones made here.</p>
      <Field label="Tunarr address" error={valid ? null : 'Use an address that starts with http:// or https://'} hint="Leave blank for the default, http://192.168.1.124:8010">
        <input className="ad-input focusable" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="http://192.168.1.124:8010" spellCheck={false} inputMode="url" />
      </Field>
      <Field label="Your Plex servers" hint="Optional. Names or IDs of Tunarr’s media sources that are yours, separated by commas. Others are treated as friends’ servers unless most of their programmes match your library.">
        <input className="ad-input focusable" value={own} onChange={(e) => setOwn(e.target.value)} spellCheck={false} />
      </Field>
      <Check checked={friends} onChange={setFriends}>Let imported channels play programmes from friends’ servers</Check>
      {summary && (
        <div className="ad-result is-ok">
          <strong>Imported {summary.channels} {summary.channels === 1 ? 'channel' : 'channels'}</strong>
          <p>{summary.created} created, {summary.updated} updated{summary.skipped ? `, ${summary.skipped} skipped` : ''}.</p>
        </div>
      )}
      {summary && report.data && <TunarrReport report={report.data} summary={summary} />}
    </Modal>
  );
}

/** Paste or upload a Syndicate channels.toml. */
export function SyndicateImport({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState('');
  const [result, setResult] = useState<SyndicateSummary | null>(null);
  const run = useImportSyndicate();
  const load = async (f: File | undefined) => { if (f) setText(await f.text()); };
  return (
    <Modal
      wide
      title="Import Syndicate config"
      onClose={onClose}
      onSubmit={(e) => { e.preventDefault(); if (text.trim()) run.mutate(text, { onSuccess: setResult }); }}
      footer={<><button type="button" className="btn focusable" onClick={onClose}>{result ? 'Done' : 'Cancel'}</button><button type="submit" className="btn btn-primary focusable" disabled={!text.trim() || run.isPending}>{run.isPending ? 'Importing…' : 'Import'}</button></>}
    >
      <p className="ad-muted">Paste the contents of Syndicate’s channels.toml, or choose the file. Channels, settings and show overrides are imported. Channels you made by hand are never overwritten.</p>
      <label className="btn btn-sm focusable" style={{ alignSelf: 'flex-start' }}>
        Choose channels.toml
        <input type="file" accept=".toml,text/plain" hidden onChange={(e) => void load(e.target.files?.[0])} />
      </label>
      <Field label="channels.toml"><textarea className="ad-input ad-textarea focusable" rows={12} value={text} onChange={(e) => setText(e.target.value)} spellCheck={false} /></Field>
      {result && (
        <div className="ad-result is-ok">
          <strong>{result.created} created, {result.updated} updated{result.skipped ? `, ${result.skipped} skipped` : ''}</strong>
          {result.warnings.length > 0 && <ul className="ad-warnings">{result.warnings.map((w, i) => <li key={i} className="is-warning">{w}</li>)}</ul>}
        </div>
      )}
    </Modal>
  );
}

/** The last Tunarr import, on the channels page. */
export function LastImport() {
  const q = useImportReport('tunarr');
  if (!q.data) return null;
  const c = importCounts(q.data.summary);
  return (
    <Card title="Last Tunarr import" actions={<Pill tone={q.data.ok ? 'ok' : 'bad'}>{q.data.ok ? `${c.rate}% matched` : 'Failed'}</Pill>}>
      <TunarrReport report={q.data} />
    </Card>
  );
}
