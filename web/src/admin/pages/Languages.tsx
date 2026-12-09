import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { usePageTitle } from '../../lib/usePageTitle';
import { Async, Card, Check, Empty, Field, PageHeader, Pill, Toggle } from '../ui';
import { proposalText, STATUS_LABEL, useLanguageAction, useLanguageConfig, useLanguageItems, useLanguageScan, useSaveLanguageConfig, type ItemStatus, type LanguageItem, type ReplaceMode } from '../languages';

const TONE: Record<ItemStatus, 'warn' | 'muted' | 'accent' | 'ok' | 'bad'> = { review: 'warn', open: 'muted', sent: 'accent', ignored: 'muted', closed: 'ok' };

function Settings() {
  const cfg = useLanguageConfig();
  const save = useSaveLanguageConfig();
  const [preferred, setPreferred] = useState<string[]>(['en']);
  const [replace, setReplace] = useState<ReplaceMode>('ask');
  const [keepOld, setKeepOld] = useState(false);
  useEffect(() => {
    if (!cfg.data) return;
    setPreferred(cfg.data.preferred);
    setReplace(cfg.data.replace);
    setKeepOld(cfg.data.keepOld);
  }, [cfg.data]);
  return (
    <Card title="Settings">
      <Async q={cfg}>
        {(c) => (
          <form
            className="ad-form"
            onSubmit={(e) => {
              e.preventDefault();
              save.mutate({ preferred, replace, keepOld });
            }}
          >
            <Field label="Wanted audio languages" hint="A copy needs an audio track in one of these. A title’s own original language is always fine too (a Korean drama in Korean is not a dub).">
              <div className="ad-checks">
                {c.languages.map((l) => (
                  <Check key={l.code} checked={preferred.includes(l.code)} onChange={(on) => setPreferred((p) => (on ? [...p, l.code] : p.filter((x) => x !== l.code)))}>
                    {l.name}
                  </Check>
                ))}
              </div>
            </Field>
            <Field label="Replace wrong-language copies" hint="Replacements are searched with the indexer and download client from Requests (native mode).">
              <select className="ad-input" value={replace} onChange={(e) => setReplace(e.target.value as ReplaceMode)}>
                <option value="off">Off (only when I ask from a title page)</option>
                <option value="ask">Ask me first (review below)</option>
                <option value="automatic">Automatic</option>
              </select>
            </Field>
            <Toggle checked={keepOld} onChange={setKeepOld} label="Keep the old copy after replacing" description="Off: the old copy is hidden from Tachyon’s catalog. The file on its source is never deleted." />
            <div className="ad-actions">
              <button type="submit" className="btn btn-primary focusable" disabled={save.isPending || preferred.length === 0}>Save</button>
            </div>
          </form>
        )}
      </Async>
    </Card>
  );
}

function Row({ i }: { i: LanguageItem }) {
  const act = useLanguageAction();
  const busy = act.isPending;
  const go = (action: 'replace' | 'another' | 'ignore' | 'retry') => act.mutate({ id: i.id, action });
  return (
    <li className="dup-item">
      <div className="dup-head">
        <Link to={`/title/${i.titleId}`} className="focusable"><strong>{i.title}{i.year ? ` (${i.year})` : ''}</strong></Link>
        <Pill tone={TONE[i.status]}>{STATUS_LABEL[i.status]}</Pill>
      </div>
      <p className="ad-muted">{i.summary}</p>
      {i.status === 'review' && i.proposal.length > 0 && (
        <ul className="dup-copies">
          {i.proposal.map((p) => (
            <li key={p.title}>
              <span className="dup-label">{p.label}</span>
              <span className="ad-muted">{proposalText(p)}</span>
            </li>
          ))}
        </ul>
      )}
      {i.detail && i.status !== 'review' && <p className="ad-muted">{i.detail}</p>}
      <div className="ad-actions">
        {i.status === 'review' && (
          <>
            <button type="button" className="btn btn-primary btn-sm focusable" disabled={busy} onClick={() => go('replace')}>Replace</button>
            <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('another')}>Find another</button>
          </>
        )}
        {i.status === 'open' && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('retry')}>Search now</button>}
        {(i.status === 'ignored' || i.status === 'sent') && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('retry')}>Search again</button>}
        {i.status !== 'ignored' && i.status !== 'closed' && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('ignore')}>Ignore</button>}
      </div>
    </li>
  );
}

export default function Languages() {
  usePageTitle('Languages');
  const q = useLanguageItems();
  const scan = useLanguageScan();
  return (
    <>
      <PageHeader
        title="Languages"
        subtitle="Copies whose audio is only in a language you don’t want, such as a German or French dub of an English title, and their English replacements."
        actions={<button type="button" className="btn focusable" disabled={scan.isPending} onClick={() => scan.mutate()}>{scan.isPending ? 'Scanning…' : 'Scan now'}</button>}
      />
      <Settings />
      <Card title="Wrong-language copies">
        <Async q={q}>
          {(d) => (d.items.length === 0 ? <Empty>No wrong-language copies. Every title has audio you want, or in its original language.</Empty> : <ul className="dup-list">{d.items.map((i) => <Row key={i.id} i={i} />)}</ul>)}
        </Async>
      </Card>
    </>
  );
}
