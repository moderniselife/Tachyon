import { useState } from 'react';
import { preDubLine, useDubCache, useDubPreDub, useDubVoices, usePurgeDubCache, type AiConfigResponse, type AiDraft } from './ai';
import { fmtBytes } from '../lib/format';
import { Card, Field, Meter, Pill, Toggle, useConfirm } from './ui';

/** Admin, AI: dubbing. The switch, languages and voices, cloning, pre-dubbing, cache and budget. */
export function DubbingCard({ data, d, setD, errors }: { data: AiConfigResponse; d: AiDraft; setD: (f: (x: AiDraft) => AiDraft) => void; errors: Record<string, string> }) {
  const c = data.config;
  const dub = d.dubbing;
  const set = <K extends keyof AiDraft['dubbing']>(k: K, v: AiDraft['dubbing'][K]) => setD((x) => ({ ...x, dubbing: { ...x.dubbing, [k]: v } }));
  const cache = useDubCache();
  const purge = usePurgeDubCache();
  const preDub = useDubPreDub(c.dubbing.preDub.enabled);
  const confirm = useConfirm();
  const [custom, setCustom] = useState('');
  const usage = data.usage.features.dubbing;
  const known = c.dubbing.knownLanguages;
  const nameOf = (code: string) => known.find((l) => l.code === code)?.name ?? code;
  const all = [...known.map((l) => l.code), ...dub.languages.filter((l) => !known.some((k) => k.code === l))];
  const toggle = (code: string, on: boolean) => set('languages', on ? [...dub.languages, code] : dub.languages.filter((l) => l !== code));
  const addCustom = () => {
    const t = custom.trim().replace('_', '-');
    if (/^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$/.test(t) && !dub.languages.includes(t)) set('languages', [...dub.languages, t]);
    setCustom('');
  };
  const [voiceLang, setVoiceLang] = useState('');
  const voices = useDubVoices(voiceLang, !!voiceLang && c.ttsConfigured);
  const needs = !c.sttConfigured ? 'speech to text' : !c.configured ? 'a language model' : !c.ttsConfigured ? 'text to speech' : null;
  const cacheInfo = cache.data;

  return (
    <Card title="AI dubbing">
      <p className="ad-hint">
        Speak a title in another language: the original audio is transcribed, translated and spoken, then offered as an extra audio track.
        Needs speech to text, a language model and text to speech above. Off until you switch it on.
      </p>
      <Toggle checked={dub.enabled} onChange={(v) => set('enabled', v)} label="Allow AI dubbing" description="Viewers can then pick a dub language in the player. Costs follow the budget below." />
      {c.dubbing.enabled && !c.available.dubbing && <p className="ad-hint ai-state"><Pill tone="warn" title="Switched on, but not usable yet">{needs ? `Needs ${needs}` : 'Not usable yet'}</Pill></p>}

      <h4 className="ai-sub">Languages</h4>
      <p className="ad-hint">People can dub into the ticked languages. Dialects such as Egyptian Arabic are languages of their own. Quality in a language nobody has checked is not guaranteed.</p>
      <div className="ai-langs">
        {all.map((code) => (
          <label key={code} className="ai-lang">
            <input type="checkbox" checked={dub.languages.includes(code)} onChange={(e) => toggle(code, e.target.checked)} />
            <span>{nameOf(code)} <span className="ad-mono">{code}</span></span>
          </label>
        ))}
      </div>
      <div className="ai-grid">
        <Field label="Another language code" hint="For example sk or ar-TN.">
          <input className="ad-input" value={custom} onChange={(e) => setCustom(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); addCustom(); } }} maxLength={20} autoComplete="off" spellCheck={false} />
        </Field>
        <div className="ai-keyrow"><button type="button" className="btn btn-sm focusable" disabled={!custom.trim()} onClick={addCustom}>Add language</button></div>
      </div>

      {dub.languages.length > 0 && (
        <>
          <h4 className="ai-sub">Voices</h4>
          <p className="ad-hint">The voice for each language. Empty uses the default voice. &ldquo;Look up&rdquo; lists what your text-to-speech provider offers (saved settings).</p>
          <div className="ai-grid">
            {dub.languages.map((code) => (
              <Field key={code} label={`${nameOf(code)} (${code})`}>
                <div className="ai-voice">
                  <input className="ad-input" value={dub.voices[code] ?? ''} onChange={(e) => set('voices', { ...dub.voices, [code]: e.target.value })} autoComplete="off" spellCheck={false} list={voiceLang === code ? 'dub-voices' : undefined} />
                  <button type="button" className="btn btn-sm focusable" disabled={!c.ttsConfigured} onClick={() => setVoiceLang(code)}>Look up</button>
                </div>
              </Field>
            ))}
          </div>
          {voiceLang && (
            <>
              <datalist id="dub-voices">{voices.data?.voices.map((v) => <option key={v.id} value={v.id}>{v.name}{v.gender ? ` (${v.gender})` : ''}</option>)}</datalist>
              <p className="ad-hint">{voices.isLoading ? 'Looking up voices...' : voices.isError ? 'The provider did not list voices. Type a voice name instead.' : `${voices.data?.voices.length ?? 0} voices for ${voiceLang}: start typing in its box to pick one.`}</p>
            </>
          )}
        </>
      )}

      <h4 className="ai-sub">Voice cloning</h4>
      <Toggle checked={dub.voiceCloning} onChange={(v) => set('voiceCloning', v)} label="Let dubs sound like the original actors" description="Off by default. A voice is made from the film's own audio at ElevenLabs (instant voice cloning), or at a local server that is OpenAI-compatible and offers custom voices (POST /audio/voices). Other providers speak in the voice you chose." />
      {dub.voiceCloning && (
        <>
          <p className="ai-test is-bad" role="note">Cloning a person&rsquo;s voice needs their consent and can be restricted by law and by the provider&rsquo;s terms. Only switch this on if you are sure it is allowed for the titles you dub. Cloning models can have their own licences: XTTS-v2, for one, is for non-commercial use only. The samples are sent to the provider, and a cloned voice counts against its plan&rsquo;s voice limit until you purge the cache.</p>
          <p className="ad-hint">It is approximate. Each film gets one cloned voice for low voices and one for high voices (told apart by pitch, so two men share a voice), made after the first few lines; lines before that are in the voice chosen above.</p>
        </>
      )}
      {cacheInfo && cacheInfo.clonedVoices > 0 && <p className="ad-hint">{cacheInfo.clonedVoices.toLocaleString('en-US')} cloned {cacheInfo.clonedVoices === 1 ? 'voice' : 'voices'} exist at the provider. Purging the cache deletes them.</p>}

      <h4 className="ai-sub">When dubs are made</h4>
      <div className="ai-grid">
        <Field label="Kept ready ahead (seconds)" hint="How far ahead of the viewer the dub is made, 12 to 90." error={errors['dubbing.leadSecs']}>
          <input className="ad-input ai-narrow" inputMode="numeric" value={dub.leadSecs} onChange={(e) => set('leadSecs', e.target.value)} />
        </Field>
        <Field label="First seconds made at once" hint="When a dub does not exist yet, this much is made first so it can start quickly." error={errors['dubbing.firstSecondsOnDemand']}>
          <input className="ad-input ai-narrow" inputMode="numeric" value={dub.firstSecondsOnDemand} onChange={(e) => set('firstSecondsOnDemand', e.target.value)} />
        </Field>
      </div>
      <Toggle checked={dub.preDubEnabled} onChange={(v) => set('preDubEnabled', v)} label="Dub popular titles ahead of time" description="The most played titles of the last 30 days are dubbed into your languages in the time window below, so they start at once. It waits while anyone is watching and keeps a fifth of the monthly budget for viewers." />
      {dub.preDubEnabled && preDub.data && <p className="ad-hint ai-state" role="status">{preDubLine(preDub.data)}</p>}
      <div className="ai-grid">
        <Field label="How many titles" error={errors['dubbing.popularCount']}>
          <input className="ad-input ai-narrow" inputMode="numeric" value={dub.popularCount} onChange={(e) => set('popularCount', e.target.value)} disabled={!dub.preDubEnabled} />
        </Field>
        <Field label="Time window (server time)" hint="Like 02:00-06:00, or anytime." error={errors['dubbing.schedule']}>
          <input className="ad-input ai-narrow" value={dub.schedule} onChange={(e) => set('schedule', e.target.value)} disabled={!dub.preDubEnabled} />
        </Field>
      </div>
      <Toggle checked={dub.kidsProfiles} onChange={(v) => set('kidsProfiles', v)} label="Allow dubbing on children's profiles" description="Off, children's profiles do not see the dub picker." />

      <h4 className="ai-sub">Budget</h4>
      <Field label="Monthly budget for dubbing (US dollars)" hint="Speech to text, translation and speech together. Leave empty for no limit of its own; the overall spending cap below still applies." error={errors['dubbing.budgetUsd']}>
        <input className="ad-input ai-narrow" inputMode="decimal" value={dub.budgetUsd} placeholder="No limit" onChange={(e) => set('budgetUsd', e.target.value)} />
      </Field>
      {usage && (
        <Meter
          label={`Dubbing in ${data.usage.month}`}
          value={dub.budgetUsd && Number(dub.budgetUsd) > 0 ? Math.min(100, ((usage.costUsd ?? 0) / Number(dub.budgetUsd)) * 100) : 0}
          text={`$${(usage.costUsd ?? 0).toFixed(2)}${c.dubbing.budgetUsd !== null ? ` of $${c.dubbing.budgetUsd.toFixed(2)}` : ' (no limit)'}, ${usage.used.toLocaleString('en-US')} audio minutes`}
        />
      )}

      <h4 className="ai-sub">Cache</h4>
      <p className="ad-hint">Dubbed audio is kept so the next viewer gets it at once. The oldest is removed when the limit is passed.</p>
      <div className="ai-grid">
        <Field label="Size limit (GB)" error={errors['dubbing.cacheGb']}>
          <input className="ad-input ai-narrow" inputMode="numeric" value={dub.cacheGb} onChange={(e) => set('cacheGb', e.target.value)} />
        </Field>
        <Field label="Folder" hint="Optional full path, for example on a large disk. A dub folder is made inside. Empty keeps it beside the other AI files." error={errors['dubbing.cachePath']}>
          <input className="ad-input" value={dub.cachePath} onChange={(e) => set('cachePath', e.target.value)} placeholder="Default" autoComplete="off" spellCheck={false} />
        </Field>
      </div>
      <div className="ai-keyrow">
        <span className="ad-hint">{cacheInfo ? `${cacheInfo.files.toLocaleString('en-US')} files, ${fmtBytes(cacheInfo.bytes, 1)} kept` : 'Cache size unknown'}</span>
        <button
          type="button"
          className="btn btn-sm btn-danger focusable"
          disabled={purge.isPending || !cacheInfo || cacheInfo.files === 0}
          onClick={async () => {
            const ok = await confirm({ title: 'Empty the dubbing cache?', body: 'Every dubbed chunk is deleted. Dubs are made again the next time someone plays them, which costs what making them cost the first time.', confirmLabel: 'Purge cache', danger: true });
            if (ok) purge.mutate();
          }}
        >
          {purge.isPending ? 'Purging...' : 'Purge cache'}
        </button>
      </div>
    </Card>
  );
}
