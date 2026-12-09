import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { Navigate, useSearchParams } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import { api, ApiError } from '../api/client';
import { Logo } from '../components/Icons';
import { useAuth } from '../lib/auth';
import { usePageTitle } from '../lib/usePageTitle';
import { errorMessage, useAddSource, useRemoveSource, useRestartServer, useSetTmdbKey, useSetupStatus, useTestNewSource } from './api';
import {
  emptyLibraries, emptySource, libraryBodies, libraryProblems, LIBRARY_PRESETS, nextStep, prevStep, slugName, sourceBody, STEP_LABELS, STEPS, suggestName, validateSource,
  validateTmdbKey, type LibraryDraft, type SourceDraft, type Step,
} from './setup';
import { ToastProvider, useToast } from './toast';
import type { ProbeResult } from './types';
import { validatePassword, validateUsername } from './validate';
import { Check, Field } from './ui';
import './admin.css';

function Steps({ now }: { now: Step }) {
  const at = STEPS.indexOf(now);
  return (
    <ol className="su-steps" aria-label="Setup steps">
      {STEPS.map((s, i) => (
        <li key={s} className={i < at ? 'is-done' : i === at ? 'is-now' : ''} aria-current={i === at ? 'step' : undefined}>{STEP_LABELS[s]}</li>
      ))}
    </ol>
  );
}

// ---- 1. the admin account -------------------------------------------------------------------

function AccountStep({ onDone }: { onDone: () => void }) {
  const { setup } = useAuth();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [shown, setShown] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const userErr = validateUsername(username);
  const passErr = validatePassword(password);
  const matchErr = password !== confirm ? 'The passwords do not match.' : null;
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    setError(null);
    if (userErr || passErr || matchErr) return;
    setBusy(true);
    try {
      await setup(username.trim(), password);
      onDone();
    } catch (err) {
      setError(err instanceof ApiError && err.status === 409 ? 'This server already has an admin. Sign in instead.' : errorMessage(err));
      setBusy(false);
    }
  };
  return (
    <form className="su-card ad-form" onSubmit={submit} noValidate>
      <h1>Create the admin account</h1>
      <p>This server is new. This account manages libraries, sources and other users; you can add family and friends later with invite links.</p>
      <Field label="Username" error={shown ? userErr : null}>
        <input className="field ad-input" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" autoCapitalize="none" autoFocus maxLength={64} />
      </Field>
      <div className="ad-form-row">
        <Field label="Password" error={shown ? passErr : null}>
          <input className="field ad-input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" />
        </Field>
        <Field label="Confirm password" error={shown ? matchErr : null}>
          <input className="field ad-input" type="password" value={confirm} onChange={(e) => setConfirm(e.target.value)} autoComplete="new-password" />
        </Field>
      </div>
      {error && <p className="auth-error" role="alert">{error}</p>}
      <div className="su-actions">
        <span />
        <button type="submit" className="btn btn-primary focusable" disabled={busy}>{busy ? 'Creating…' : 'Create account'}</button>
      </div>
    </form>
  );
}

// ---- 2. a source ----------------------------------------------------------------------------

function ProbeNote({ p }: { p: ProbeResult }) {
  return (
    <p className={`su-probe ${p.ok ? 'is-ok' : 'is-bad'}`} role="status">
      {p.ok ? `Connected in ${p.latencyMs} ms.` : `Could not connect${p.error ? `: ${p.error}` : '.'}`}
    </p>
  );
}

function SourceStep({ existing, added, onBack, onNext }: { existing: string[]; added: string[]; onBack: () => void; onNext: () => void }) {
  const [d, setD] = useState<SourceDraft>(emptySource);
  const [shown, setShown] = useState(false);
  const [probe, setProbe] = useState<ProbeResult | null>(null);
  const test = useTestNewSource();
  const add = useAddSource();
  const remove = useRemoveSource();
  const set = (patch: Partial<SourceDraft>) => {
    setD((x) => ({ ...x, ...patch }));
    setProbe(null);
  };
  const connErr = validateSource(d, existing, false);
  const errs = validateSource(d, existing, true);
  const runTest = async () => {
    setShown(true);
    if (connErr.root || connErr.baseUrl) return;
    setProbe(null);
    setProbe(await test.mutateAsync({ ...sourceBody(d), name: d.name.trim() || 'test' }).catch(() => null));
  };
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    if (Object.keys(errs).length) return;
    try {
      await add.mutateAsync(sourceBody(d));
      setD(emptySource());
      setProbe(null);
      setShown(false);
    } catch {
      // the toast says why
    }
  };
  return (
    <div className="su-card">
      <h1>Add a source</h1>
      <p>A source is where your files live: a folder on this machine (a disk, a NAS share, a mount) or a WebDAV / HTTP server. You can add more later under Sources.</p>
      {existing.length > 0 && (
        <ul className="su-list" aria-label="Sources so far">
          {existing.map((n) => (
            <li key={n}>
              <span><strong>{n}</strong>{added.includes(n) ? '' : ' (from the config file)'}</span>
              {added.includes(n) && <button type="button" className="btn btn-sm focusable" onClick={() => remove.mutate(n)} disabled={remove.isPending}>Remove</button>}
            </li>
          ))}
        </ul>
      )}
      <form className="ad-form" onSubmit={submit} noValidate>
        <div className="su-seg" role="radiogroup" aria-label="Kind of source">
          <button type="button" role="radio" aria-checked={d.kind === 'local'} className={`focusable ${d.kind === 'local' ? 'is-on' : ''}`} onClick={() => set({ kind: 'local' })}><strong>Folder</strong><br /><span className="ad-hint">On this machine</span></button>
          <button type="button" role="radio" aria-checked={d.kind === 'http'} className={`focusable ${d.kind === 'http' ? 'is-on' : ''}`} onClick={() => set({ kind: 'http' })}><strong>WebDAV / HTTP</strong><br /><span className="ad-hint">Another server</span></button>
        </div>
        {d.kind === 'local' ? (
          <Field label="Folder" hint="The full path on the server. In Docker, the path inside the container (for example /media)." error={shown ? errs.root : null}>
            <input className="field ad-input" value={d.root} placeholder="/mnt/media" onChange={(e) => set({ root: e.target.value, name: d.name || suggestName({ ...d, root: e.target.value }) })} autoCapitalize="none" spellCheck={false} />
          </Field>
        ) : (
          <>
            <Field label="Address" hint="Every file path is added to this address." error={shown ? errs.baseUrl : null}>
              <input className="field ad-input" value={d.baseUrl} placeholder="https://dav.example.com/media" onChange={(e) => set({ baseUrl: e.target.value, name: d.name || suggestName({ ...d, baseUrl: e.target.value }) })} autoCapitalize="none" spellCheck={false} />
            </Field>
            <div className="ad-form-row">
              <Field label="User (optional)"><input className="field ad-input" value={d.user} onChange={(e) => set({ user: e.target.value })} autoComplete="off" autoCapitalize="none" /></Field>
              <Field label="Password (optional)"><input className="field ad-input" type="password" value={d.password} onChange={(e) => set({ password: e.target.value })} autoComplete="new-password" /></Field>
            </div>
          </>
        )}
        <Field label="Name" hint="Short, lowercase. Used in stream addresses." error={shown ? errs.name : null}>
          <input className="field ad-input" value={d.name} onChange={(e) => setD({ ...d, name: slugName(e.target.value) || e.target.value.toLowerCase() })} autoCapitalize="none" spellCheck={false} />
        </Field>
        {probe && <ProbeNote p={probe} />}
        <div className="ad-form-actions">
          <button type="button" className="btn focusable" onClick={() => void runTest()} disabled={test.isPending}>{test.isPending ? 'Testing…' : 'Test connection'}</button>
          <button type="submit" className="btn btn-primary focusable" disabled={add.isPending}>{add.isPending ? 'Adding…' : 'Add source'}</button>
        </div>
      </form>
      <div className="su-actions">
        <button type="button" className="btn focusable" onClick={onBack}>Back</button>
        <div>
          <button type="button" className="btn btn-primary focusable" onClick={onNext}>{existing.length ? 'Next' : 'Skip for now'}</button>
        </div>
      </div>
    </div>
  );
}

// ---- 3. libraries ---------------------------------------------------------------------------

function LibrariesStep({ sources, onBack, onNext }: { sources: string[]; onBack: () => void; onNext: () => void }) {
  const qc = useQueryClient();
  const toast = useToast();
  const [drafts, setDrafts] = useState<LibraryDraft[]>(() => emptyLibraries(sources[0] ?? ''));
  const [shown, setShown] = useState(false);
  const [busy, setBusy] = useState(false);
  const problems = useMemo(() => libraryProblems(drafts, sources), [drafts, sources]);
  const patch = (kind: LibraryDraft['kind'], p: Partial<LibraryDraft>) => setDrafts((ds) => ds.map((d) => (d.kind === kind ? { ...d, ...p } : d)));
  const create = async () => {
    setShown(true);
    const bodies = libraryBodies(drafts);
    if (!bodies.length) return onNext();
    if (problems.length) return;
    setBusy(true);
    let made = 0;
    try {
      for (const b of bodies) {
        await api.post('/admin/libraries', b);
        made += 1;
        // a library that exists is not created twice if a later one fails and the admin retries
        patch(b.kind, { enabled: false });
      }
      toast.success(`Created ${made} ${made === 1 ? 'library' : 'libraries'}.`);
      void qc.invalidateQueries({ queryKey: ['admin'] });
      onNext();
    } catch (e) {
      toast.error(`${made ? `Created ${made}, then: ` : ''}${errorMessage(e)}`);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="su-card">
      <h1>Create libraries</h1>
      <p>Libraries sort your files into shelves. Tick what you have, pick the source, and optionally the folder inside it (for example <span className="ad-mono">Movies</span>). You can change all of this later.</p>
      {sources.length === 0 && <p className="su-probe is-bad" role="status">No source yet, so there is nothing to put in a library. Go back and add one, or skip this step.</p>}
      <div className="ad-stack">
        {drafts.map((d) => {
          const preset = LIBRARY_PRESETS.find((p) => p.kind === d.kind)!;
          const mine = shown ? problems.filter((p) => p.kind === d.kind) : [];
          return (
            <div key={d.kind} className={`su-lib ${d.enabled ? 'is-on' : ''}`}>
              <Check checked={d.enabled} onChange={(v) => patch(d.kind, { enabled: v, source: d.source || sources[0] || '' })} disabled={sources.length === 0}><strong>{preset.label}</strong></Check>
              <span className="ad-hint">{preset.hint}</span>
              {d.enabled && (
                <div className="su-lib-fields">
                  <Field label="Name"><input className="field ad-input" value={d.name} onChange={(e) => patch(d.kind, { name: e.target.value })} maxLength={80} /></Field>
                  <Field label="Source">
                    <select className="field ad-input" value={d.source} onChange={(e) => patch(d.kind, { source: e.target.value })}>
                      <option value="">Pick…</option>
                      {sources.map((s) => <option key={s} value={s}>{s}</option>)}
                    </select>
                  </Field>
                  <Field label="Folder (optional)"><input className="field ad-input" value={d.prefix} placeholder={preset.name} onChange={(e) => patch(d.kind, { prefix: e.target.value })} autoCapitalize="none" spellCheck={false} /></Field>
                  {mine.map((p) => <span key={p.text} className="ad-err" role="alert">{p.text}</span>)}
                </div>
              )}
            </div>
          );
        })}
      </div>
      <div className="su-actions">
        <button type="button" className="btn focusable" onClick={onBack} disabled={busy}>Back</button>
        <div>
          <button type="button" className="btn focusable" onClick={onNext} disabled={busy}>Skip</button>
          <button type="button" className="btn btn-primary focusable" onClick={() => void create()} disabled={busy}>{busy ? 'Creating…' : drafts.some((d) => d.enabled) ? 'Create libraries' : 'Next'}</button>
        </div>
      </div>
    </div>
  );
}

// ---- 4. metadata ----------------------------------------------------------------------------

function MetadataStep({ configured, onBack, onNext }: { configured: boolean; onBack: () => void; onNext: () => void }) {
  const [key, setKey] = useState('');
  const [shown, setShown] = useState(false);
  const save = useSetTmdbKey();
  const err = validateTmdbKey(key);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setShown(true);
    if (err || !key.trim()) return;
    try {
      await save.mutateAsync(key.trim());
      onNext();
    } catch {
      // the toast says why
    }
  };
  return (
    <form className="su-card ad-form" onSubmit={submit} noValidate>
      <h1>Posters and descriptions</h1>
      <p>
        Tachyon fetches artwork, summaries and cast from TMDB. This is optional: without a key your files still play, with names taken from the file names.
        A free key takes a minute at <a className="ad-link focusable" href="https://www.themoviedb.org/settings/api" target="_blank" rel="noreferrer">themoviedb.org/settings/api</a>.
      </p>
      {configured && <p className="su-probe is-ok" role="status">A TMDB key is already saved.</p>}
      <Field label="TMDB API key (optional)" hint="The v3 key, or the v4 read access token." error={shown ? err : null}>
        <input className="field ad-input" value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" autoCapitalize="none" spellCheck={false} />
      </Field>
      <div className="su-actions">
        <button type="button" className="btn focusable" onClick={onBack}>Back</button>
        <div>
          <button type="button" className="btn focusable" onClick={onNext}>{configured ? 'Next' : 'Skip'}</button>
          <button type="submit" className="btn btn-primary focusable" disabled={save.isPending || !key.trim()}>{save.isPending ? 'Checking…' : 'Save key'}</button>
        </div>
      </div>
    </form>
  );
}

// ---- 5. done --------------------------------------------------------------------------------

/** Wait for the server to go away and come back after a restart. */
async function waitForRestart(): Promise<boolean> {
  const up = async () => {
    try {
      return (await fetch('/health', { cache: 'no-store' })).ok;
    } catch {
      return false;
    }
  };
  await new Promise((r) => setTimeout(r, 1500));
  for (let i = 0; i < 90; i++) {
    if (await up()) return true;
    await new Promise((r) => setTimeout(r, 1000));
  }
  return false;
}

function DoneStep({ onBack }: { onBack: () => void }) {
  const q = useSetupStatus();
  const restart = useRestartServer();
  const [state, setState] = useState<'idle' | 'restarting' | 'failed'>('idle');
  const s = q.data;
  const go = (to: string) => window.location.assign(to);
  const doRestart = async () => {
    try {
      await restart.mutateAsync(undefined);
    } catch {
      return;
    }
    setState('restarting');
    if (await waitForRestart()) go('/admin');
    else setState('failed');
  };
  return (
    <div className="su-card">
      <h1>{s?.restartRequired ? 'One more thing: restart' : 'All set'}</h1>
      {s ? (
        <>
          <ul className="su-list" aria-label="Summary">
            <li><span>Sources</span><strong>{s.sources.length}</strong></li>
            <li><span>Libraries</span><strong>{s.libraries}</strong></li>
            <li><span>TMDB key</span><strong>{s.tmdb.configured ? 'saved' : 'not set'}</strong></li>
          </ul>
          {s.restartRequired && (
            <p>
              The sources{s.tmdb.pendingRestart ? ' and key' : ''} you added start working after Tachyon restarts. Your files are scanned right after that, and the first titles appear within minutes.
              {!s.canRestart && ' This server is not running under systemd or Docker, so restart it yourself, then open the admin dashboard.'}
            </p>
          )}
          {state === 'restarting' && <p className="su-probe" role="status">Restarting… this takes a few seconds.</p>}
          {state === 'failed' && <p className="su-probe is-bad" role="alert">The server did not come back within 90 seconds. Check its logs, then reload this page.</p>}
          <div className="su-actions">
            <button type="button" className="btn focusable" onClick={onBack} disabled={state === 'restarting'}>Back</button>
            <div>
              {s.restartRequired && s.canRestart ? (
                <button type="button" className="btn btn-primary focusable" onClick={() => void doRestart()} disabled={state === 'restarting' || restart.isPending}>Restart now</button>
              ) : null}
              <button type="button" className={`btn focusable ${s.restartRequired && s.canRestart ? '' : 'btn-primary'}`} onClick={() => go('/admin')}>Open the admin dashboard</button>
              <button type="button" className="btn focusable" onClick={() => go('/')}>Go to Tachyon</button>
            </div>
          </div>
        </>
      ) : (
        <p role="status">Checking…</p>
      )}
    </div>
  );
}

// ---- the wizard -----------------------------------------------------------------------------

function Wizard({ start }: { start: Step }) {
  const [step, setStep] = useState<Step>(start);
  const status = useSetupStatus();
  const go = (s: Step) => {
    setStep(s);
    window.scrollTo?.({ top: 0 });
  };
  const sources = status.data?.sources ?? [];
  return (
    <div className="su">
      <div className="su-wrap">
        <div className="su-brand"><Logo size={32} /><span>Tachyon</span></div>
        <Steps now={step} />
        {step === 'account' && <AccountStep onDone={() => go('source')} />}
        {step === 'source' && <SourceStep existing={sources} added={status.data?.addedInWebApp ?? []} onBack={() => go('account')} onNext={() => go(nextStep('source'))} />}
        {step === 'libraries' && <LibrariesStep sources={sources} onBack={() => go(prevStep('libraries'))} onNext={() => go('metadata')} />}
        {step === 'metadata' && <MetadataStep configured={!!status.data?.tmdb.configured} onBack={() => go('libraries')} onNext={() => go('done')} />}
        {step === 'done' && <DoneStep onBack={() => go('metadata')} />}
      </div>
    </div>
  );
}

/** /setup: the first-run wizard. Public while the server has no users; afterwards admins can reopen it. */
export default function Setup() {
  usePageTitle('Set up');
  const { token, user } = useAuth();
  const [params] = useSearchParams();
  const [needed, setNeeded] = useState<boolean | null>(null);
  useEffect(() => {
    let off = false;
    api.get<{ needed: boolean }>('/auth/setup').then((r) => !off && setNeeded(!!r.needed), () => !off && setNeeded(false));
    return () => { off = true; };
  }, []);
  if (needed === null) return <main className="su" id="main"><p role="status" className="ad-hint">Loading…</p></main>;
  const asked = STEPS.find((s) => s === params.get('step'));
  if (needed) return <ToastProvider><Wizard start="account" /></ToastProvider>;
  if (token && user?.admin) return <ToastProvider><Wizard start={asked && asked !== 'account' ? asked : 'source'} /></ToastProvider>;
  return <Navigate to={token ? '/' : '/login'} replace />;
}
