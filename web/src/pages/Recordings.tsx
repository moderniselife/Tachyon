import { useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { fmtDay, fmtRange, useCancelRecording, useCreateRule, useDeleteRule, useRecordings, useRules, useUpdateRule, type Recording, type Rule } from '../api/livetv';
import { Skel } from '../components/Skeleton';
import { fmtBytes } from '../lib/format';
import { usePageTitle } from '../lib/usePageTitle';

type Tab = 'scheduled' | 'recorded' | 'rules';

function RecRow({ r, children }: { r: Recording; children?: React.ReactNode }) {
  return (
    <li className={`rec-row rec-${r.state}`}>
      <div className="rec-main">
        <span className="rec-title">{r.title}{r.episodeNum ? <i> {r.episodeNum}</i> : null}</span>
        <span className="rec-meta">{r.channelName} · {fmtDay(r.start)} {fmtRange(r.start, r.stop)}{r.sizeBytes ? ` · ${fmtBytes(r.sizeBytes)}` : ''}</span>
        {r.subtitle && <span className="rec-meta">{r.subtitle}</span>}
        {r.detail && <span className={`rec-detail ${r.state === 'conflict' ? 'is-conflict' : ''}`}>{r.detail}</span>}
      </div>
      <span className={`rec-state rec-${r.state}`}>{r.state === 'conflict' ? 'Conflict' : r.state === 'recording' ? 'Recording' : r.state === 'scheduled' ? 'Scheduled' : r.state === 'recorded' ? 'Recorded' : r.state}</span>
      <div className="rec-actions">{children}</div>
    </li>
  );
}

function Scheduled({ items }: { items: Recording[] }) {
  const cancel = useCancelRecording();
  const list = items.filter((r) => ['scheduled', 'conflict', 'recording'].includes(r.state)).sort((a, b) => a.start.localeCompare(b.start));
  const conflicts = list.filter((r) => r.state === 'conflict').length;
  if (list.length === 0) return <p className="empty">Nothing scheduled. Pick a programme in the guide and press Record.</p>;
  return (
    <>
      {conflicts > 0 && <p className="rec-banner" role="status">{conflicts} recording{conflicts > 1 ? 's' : ''} can’t run: every tuner is busy at that time.</p>}
      <ul className="rec-list">
        {list.map((r) => (
          <RecRow key={r.id} r={r}>
            <button type="button" className="btn focusable" onClick={() => cancel.mutate(r.id)} disabled={cancel.isPending}>{r.state === 'recording' ? 'Stop' : 'Cancel'}</button>
          </RecRow>
        ))}
      </ul>
    </>
  );
}

function Recorded({ items }: { items: Recording[] }) {
  const del = useCancelRecording();
  const list = items.filter((r) => r.state === 'recorded' || r.state === 'failed').sort((a, b) => b.start.localeCompare(a.start));
  if (list.length === 0) return <p className="empty">No recordings yet.</p>;
  return (
    <ul className="rec-list">
      {list.map((r) => (
        <RecRow key={r.id} r={r}>
          {r.titleId ? <Link to={`/play/${r.titleId}`} className="btn btn-primary focusable">Watch</Link> : r.state === 'recorded' ? <span className="rec-meta">Adding to library…</span> : null}
          <button type="button" className="btn focusable" onClick={() => window.confirm(`Delete “${r.title}” and its file?`) && del.mutate(r.id)} disabled={del.isPending}>Delete</button>
        </RecRow>
      ))}
    </ul>
  );
}

function RuleRow({ r }: { r: Rule }) {
  const upd = useUpdateRule();
  const del = useDeleteRule();
  return (
    <li className="rec-row">
      <div className="rec-main">
        <span className="rec-title">{r.kind === 'series' ? r.title : `“${r.keyword}”`}</span>
        <span className="rec-meta">
          {r.kind === 'series' ? 'Series' : 'Keyword'}{r.newOnly ? ' · new episodes only' : ' · all episodes'}{r.keepLast ? ` · keep last ${r.keepLast}` : ''} · +{Math.round(r.padBeforeSecs / 60)}/{Math.round(r.padAfterSecs / 60)} min padding
        </span>
      </div>
      <div className="rec-actions">
        <button type="button" className="chip focusable" aria-pressed={r.newOnly} onClick={() => upd.mutate({ id: r.id, newOnly: !r.newOnly })}>New only</button>
        <button type="button" className="chip focusable" aria-pressed={r.enabled} onClick={() => upd.mutate({ id: r.id, enabled: !r.enabled })}>{r.enabled ? 'On' : 'Off'}</button>
        <button type="button" className="btn focusable" onClick={() => window.confirm('Delete this rule and its scheduled recordings?') && del.mutate(r.id)}>Delete</button>
      </div>
    </li>
  );
}

function Rules() {
  const { data, isLoading } = useRules();
  const create = useCreateRule();
  const [kind, setKind] = useState<'series' | 'keyword'>('keyword');
  const [text, setText] = useState('');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const t = text.trim();
    if (!t) return;
    create.mutate(kind === 'series' ? { kind, title: t } : { kind, keyword: t }, { onSuccess: () => setText('') });
  };
  return (
    <>
      <form className="rule-form" onSubmit={submit}>
        <select value={kind} onChange={(e) => setKind(e.target.value as 'series' | 'keyword')} aria-label="Rule type">
          <option value="keyword">Keyword</option>
          <option value="series">Series title</option>
        </select>
        <input value={text} onChange={(e) => setText(e.target.value)} placeholder={kind === 'series' ? 'Exact show title' : 'Word in title, description or category'} aria-label="Rule text" />
        <button type="submit" className="btn btn-primary focusable" disabled={create.isPending || !text.trim()}>Add rule</button>
      </form>
      {create.error && <p className="sheet-error" role="alert">{(create.error as Error).message}</p>}
      {isLoading && <Skel style={{ height: 64, borderRadius: 14 }} />}
      {data && data.length === 0 && <p className="empty">No rules. Use “Record series” on a programme, or add a keyword above.</p>}
      <ul className="rec-list">{data?.map((r) => <RuleRow key={r.id} r={r} />)}</ul>
    </>
  );
}

export default function Recordings() {
  usePageTitle('Recordings');
  const [params, setParams] = useSearchParams();
  const tab = (['scheduled', 'recorded', 'rules'].includes(params.get('tab') ?? '') ? params.get('tab') : 'scheduled') as Tab;
  const { data, isLoading, error } = useRecordings();
  const setTab = (t: Tab) => setParams({ tab: t }, { replace: true });
  return (
    <div className="recordings">
      <div className="lib-head">
        <div className="lib-title"><h1>Recordings</h1><span>{data ? `${data.filter((r) => r.state === 'recorded').length} recorded` : ' '}</span></div>
        <div className="chips">
          {(['scheduled', 'recorded', 'rules'] as Tab[]).map((t) => (
            <button key={t} type="button" className={`chip focusable ${tab === t ? 'is-on' : ''}`} onClick={() => setTab(t)}>{t[0].toUpperCase() + t.slice(1)}</button>
          ))}
          <Link to="/live" className="chip focusable">Guide</Link>
        </div>
      </div>
      {error && <div className="page-error"><p>{(error as Error).message}</p></div>}
      {isLoading && <Skel style={{ height: 64, borderRadius: 14 }} />}
      {data && tab === 'scheduled' && <Scheduled items={data} />}
      {data && tab === 'recorded' && <Recorded items={data} />}
      {tab === 'rules' && <Rules />}
    </div>
  );
}
