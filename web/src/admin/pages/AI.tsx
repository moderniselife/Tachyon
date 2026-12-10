import { useEffect, useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import { usePageTitle } from '../../lib/usePageTitle';
import { budgetPercent, formatUsage } from '../../lib/ai';
import {
  AI_FEATURES, LLM_PROVIDERS, STT_PROVIDERS, buildUpdate, draftErrors, draftFromConfig, useAiConfig, useSaveAiConfig, useTestAi,
  type AiConfigResponse, type AiDraft, type AiTestResult,
} from '../ai';
import { Async, Card, Field, Meter, PageHeader, Pill, Toggle } from '../ui';

type Section = 'llm' | 'stt' | 'posterLlm';
type Target = 'llm' | 'stt' | 'posters';

function Provider({ section, d, setD, errors, hasKey }: { section: Section; d: AiDraft; setD: (f: (x: AiDraft) => AiDraft) => void; errors: Record<string, string>; hasKey: boolean }) {
  const cur = d[section];
  const set = (k: string, v: string | boolean) => setD((x) => ({ ...x, [section]: { ...x[section], [k]: v } }));
  const providers = section === 'stt' ? STT_PROVIDERS : LLM_PROVIDERS;
  const hint = providers.find((p) => p.id === cur.provider)?.hint;
  const compat = cur.provider.endsWith('compatible') || cur.provider === 'whisper-cpp';
  return (
    <div className="ai-grid">
      <Field label="Provider" hint={hint ?? 'Off until you pick one.'}>
        <select className="ad-input" value={cur.provider} onChange={(e) => set('provider', e.target.value)}>
          <option value="">{section === 'posterLlm' ? 'Same as the language model' : 'Not configured'}</option>
          {providers.map((p) => <option key={p.id} value={p.id}>{p.label}</option>)}
        </select>
      </Field>
      <Field label="Model" hint={section === 'stt' ? 'For example whisper-1' : section === 'posterLlm' ? 'One that can see pictures, for example claude-haiku-5-5 or gpt-4o-mini' : 'For example claude-sonnet-4-5 or gpt-4o-mini'}>
        <input className="ad-input" value={cur.model} onChange={(e) => set('model', e.target.value)} autoComplete="off" spellCheck={false} />
      </Field>
      <Field label="Base URL" hint={compat ? 'Required for this provider.' : 'Leave empty for the official endpoint.'} error={errors[`${section}.baseUrl`]}>
        <input className="ad-input" value={cur.baseUrl} onChange={(e) => set('baseUrl', e.target.value)} placeholder="http://localhost:1234" autoComplete="off" spellCheck={false} />
      </Field>
      <Field
        label="API key"
        hint={cur.clearKey ? 'The saved key will be removed when you save.' : hasKey ? 'A key is saved on the server and is never shown. Type a new one to replace it.' : 'Stored on the server only. Never sent back to the browser.'}
        error={errors[`${section}.apiKey`]}
      >
        <input
          className="ad-input"
          type="password"
          value={cur.apiKey}
          onChange={(e) => set('apiKey', e.target.value)}
          placeholder={hasKey && !cur.clearKey ? 'Saved' : ''}
          autoComplete="new-password"
          spellCheck={false}
        />
      </Field>
      {section === 'stt' && (
        <Field label="Spoken language" hint="Optional ISO code such as en. Empty lets the model detect it.">
          <input className="ad-input" value={d.stt.language} onChange={(e) => set('language', e.target.value)} maxLength={8} />
        </Field>
      )}
      {hasKey && (
        <div className="ai-keyrow">
          <Pill tone={cur.clearKey ? 'warn' : 'ok'}>{cur.clearKey ? 'Key will be removed' : 'Key saved'}</Pill>
          <button type="button" className="btn btn-sm focusable" onClick={() => set('clearKey', !cur.clearKey)}>{cur.clearKey ? 'Keep the key' : 'Remove the key'}</button>
        </div>
      )}
    </div>
  );
}

const TEST_NAMES: Record<Target, string> = { llm: 'Model', stt: 'Speech-to-text', posters: 'Posters model' };

function TestResult({ r, which }: { r: AiTestResult; which: Target }) {
  const t = r[which];
  if (!t) return null;
  const name = TEST_NAMES[which];
  return (
    <p className={`ai-test ${t.ok ? 'is-ok' : 'is-bad'}`} role="status">
      {t.ok ? `${name} answered in ${t.ms} ms${'reply' in t && t.reply ? `: “${t.reply.trim()}”` : '.'}` : `${name} failed: ${t.error ?? 'no answer'}`}
    </p>
  );
}

function Form({ data }: { data: AiConfigResponse }) {
  const c = data.config;
  const save = useSaveAiConfig();
  const test = useTestAi();
  const [d, setD] = useState<AiDraft>(() => draftFromConfig(c));
  const [result, setResult] = useState<AiTestResult>({});
  useEffect(() => setD(draftFromConfig(c)), [c]);
  const errors = useMemo(() => draftErrors(d), [d]);
  const update = useMemo(() => buildUpdate(d, c), [d, c]);
  const dirty = Object.keys(update).length > 0;
  const valid = Object.keys(errors).length === 0;
  const runTest = (target: Target) =>
    test.mutate({ ...update, target, ...(target === 'stt' ? { llm: undefined, posterLlm: undefined } : { stt: undefined }) }, { onSuccess: (r) => setResult((p) => ({ ...p, ...r })) });
  const setFeature = (k: (typeof AI_FEATURES)[number]['key'], v: boolean) => setD((x) => ({ ...x, features: { ...x.features, [k]: v } }));

  return (
    <form onSubmit={(e) => { e.preventDefault(); if (valid && dirty) save.mutate(update); }} className="ai-form">
      <Card title="Kill switch">
        <Toggle checked={d.killSwitch} onChange={(v) => setD((x) => ({ ...x, killSwitch: v }))} label="Turn all AI features off" description="Stops every model and speech call at once. Settings and keys are kept." />
        <p className="ad-hint ai-state">
          {c.killSwitch ? <Pill tone="warn">Off by kill switch</Pill> : c.configured ? <Pill tone="ok">Model configured</Pill> : <Pill tone="muted">Nothing configured: all AI features are off</Pill>}
        </p>
      </Card>

      <Card title="Language model" actions={<button type="button" className="btn btn-sm focusable" disabled={test.isPending || !valid} onClick={() => runTest('llm')}>{test.isPending && test.variables?.target === 'llm' ? 'Testing...' : 'Test connection'}</button>}>
        <p className="ad-hint">Translation, the organisation assistant, natural-language search and recaps use this.</p>
        <Provider section="llm" d={d} setD={setD} errors={errors} hasKey={c.llm.hasKey} />
        <TestResult r={result} which="llm" />
      </Card>

      <Card title="Speech to text" actions={<button type="button" className="btn btn-sm focusable" disabled={test.isPending || !valid} onClick={() => runTest('stt')}>{test.isPending && test.variables?.target === 'stt' ? 'Testing...' : 'Test connection'}</button>}>
        <p className="ad-hint">AI subtitles use this. An OpenAI-compatible /v1/audio/transcriptions endpoint or a whisper.cpp server.</p>
        <Provider section="stt" d={d} setD={setD} errors={errors} hasKey={c.stt.hasKey} />
        <TestResult r={result} which="stt" />
      </Card>

      <Card title="Posters model" actions={<button type="button" className="btn btn-sm focusable" disabled={test.isPending || !valid} onClick={() => runTest('posters')}>{test.isPending && test.variables?.target === 'posters' ? 'Testing...' : 'Test connection'}</button>}>
        <p className="ad-hint">
          Optional. Generated posters can use their own provider, model and key, so their cost is kept apart. Leave the provider on &ldquo;Same as the language model&rdquo; to use the one above.
          {' '}{c.posterLlm.configured ? <Pill tone="ok">Own model set</Pill> : <Pill tone="muted">Uses the language model</Pill>}
        </p>
        <Provider section="posterLlm" d={d} setD={setD} errors={errors} hasKey={c.posterLlm.hasKey} />
        <TestResult r={result} which="posters" />
      </Card>

      <Card title="Features and budgets">
        <p className="ad-hint">Each feature is off until you switch it on. A budget caps this month&rsquo;s use; leave it empty for no limit, or 0 to block it.</p>
        <ul className="ai-features">
          {AI_FEATURES.map((f) => {
            const u = data.usage.features[f.key];
            const available = c.available[f.key];
            return (
              <li key={f.key}>
                <Toggle checked={d.features[f.key]} onChange={(v) => setFeature(f.key, v)} label={f.label} description={f.description} />
                <div className="ai-budget">
                  <Field label={`Monthly budget (${f.unit})`} error={errors[`budgets.${f.key}`]}>
                    <input className="ad-input" inputMode="numeric" value={d.budgets[f.key]} placeholder="No limit" onChange={(e) => setD((x) => ({ ...x, budgets: { ...x.budgets, [f.key]: e.target.value } }))} />
                  </Field>
                  <Meter label={`Used in ${data.usage.month}`} value={budgetPercent(u.used, u.budget)} text={formatUsage(u.used, u.budget, f.unit)} />
                  {c.features[f.key] && !available && <Pill tone="warn" title="Switched on, but not usable yet">{f.key === 'subtitles' && !c.sttConfigured ? 'Needs speech-to-text' : f.key === 'posters' ? 'Needs a model (its own or the language model)' : 'Needs a configured model'}</Pill>}
                </div>
              </li>
            );
          })}
        </ul>
      </Card>

      <Card title="Organisation assistant">
        <Toggle checked={d.autoApply.enabled} onChange={(v) => setD((x) => ({ ...x, autoApply: { ...x.autoApply, enabled: v } }))} label="Apply confident proposals automatically" description="Off by default. Automatic changes are logged and can be undone from the review queue." />
        <Field label="Confidence needed" hint="Between 0.5 and 1. Proposals below this wait for you." error={errors.threshold}>
          <input className="ad-input ai-narrow" inputMode="decimal" value={d.autoApply.threshold} onChange={(e) => setD((x) => ({ ...x, autoApply: { ...x.autoApply, threshold: e.target.value } }))} disabled={!d.autoApply.enabled} />
        </Field>
        <p className="ad-hint">
          {data.proposals.pending} waiting for review. <Link to="/admin/review" className="ai-link">Open the review queue</Link>
        </p>
      </Card>

      <Card title="Timeouts and retries">
        <div className="ai-grid">
          <Field label="Model timeout (seconds)" error={errors.timeoutSecs}>
            <input className="ad-input" inputMode="numeric" value={d.timeoutSecs} onChange={(e) => setD((x) => ({ ...x, timeoutSecs: e.target.value }))} />
          </Field>
          <Field label="Retries" hint="For rate limits (429), overloads and timeouts." error={errors.retries}>
            <input className="ad-input" inputMode="numeric" value={d.retries} onChange={(e) => setD((x) => ({ ...x, retries: e.target.value }))} />
          </Field>
        </div>
      </Card>

      <div className="ai-save">
        <button type="submit" className="btn btn-primary focusable" disabled={!dirty || !valid || save.isPending}>{save.isPending ? 'Saving...' : 'Save changes'}</button>
        <button type="button" className="btn focusable" disabled={!dirty} onClick={() => { setD(draftFromConfig(c)); setResult({}); }}>Discard</button>
      </div>
    </form>
  );
}

export default function AI() {
  usePageTitle('AI');
  const q = useAiConfig();
  return (
    <>
      <PageHeader title="AI" subtitle="Bring your own model. Nothing leaves this server until you configure a provider and switch a feature on." />
      <Async q={q}>{(data) => <Form data={data} />}</Async>
    </>
  );
}
