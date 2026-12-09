import { useState } from 'react';
import { Field, Modal, Pill } from '../ui';
import { useChannels, useDraftChannel, useSaveChannel, useSuggestLineup } from '../channelsApi';
import { CLASSIFICATION_OPTIONS, nextNumber, type Classification, type LineupSuggestion, type TemplateDraft } from '../channels';
import { Timeline } from './ChannelSchedule';
import '../channels.css';

/** Write a brief, look at the draft template and a planned day, then save it as an AI channel. */
export function CreateWithAi({ onClose }: { onClose: () => void }) {
  const channels = useChannels();
  const [brief, setBrief] = useState('');
  const [classification, setClassification] = useState<Classification>('subscription');
  const [draft, setDraft] = useState<TemplateDraft | null>(null);
  const [name, setName] = useState('');
  const [number, setNumber] = useState('');
  const make = useDraftChannel();
  const save = useSaveChannel();
  const taken = (channels.data ?? []).some((c) => String(c.number) === number.trim());
  const numberOk = /^\d+$/.test(number.trim()) && Number(number) > 0 && !taken;

  const run = () => make.mutate({ brief: brief.trim(), classification }, { onSuccess: (d) => { setDraft(d); setName(d.name); setNumber((n) => n || String(nextNumber(channels.data ?? []))); } });
  const keep = () => draft && save.mutate({ body: { number: Number(number), name: name.trim(), kind: 'ai', brief: brief.trim(), classification: draft.classification, template: draft.template, enabled: true } }, { onSuccess: onClose });

  return (
    <Modal
      wide
      title="Create a channel with AI"
      onClose={onClose}
      onSubmit={(e) => { e.preventDefault(); if (!draft && brief.trim()) run(); }}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          {draft && <button type="button" className="btn focusable" disabled={make.isPending || !brief.trim()} onClick={run}>Draft again</button>}
          {draft ? <button type="button" className="btn btn-primary focusable" disabled={!numberOk || !name.trim() || save.isPending} onClick={keep}>Save channel</button> : <button type="submit" className="btn btn-primary focusable" disabled={!brief.trim() || make.isPending}>{make.isPending ? 'Drafting…' : 'Draft channel'}</button>}
        </>
      }
    >
      <Field label="What should the channel be?" hint="For example: classic sitcoms in the evening, cartoons for kids at breakfast.">
        <textarea className="ad-input ad-textarea focusable" rows={4} value={brief} onChange={(e) => setBrief(e.target.value)} />
      </Field>
      <Field label="Classification policy" hint={CLASSIFICATION_OPTIONS.find((o) => o.value === classification)?.hint}>
        <select className="ad-input" value={classification} onChange={(e) => setClassification(e.target.value as Classification)}>
          {CLASSIFICATION_OPTIONS.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
        </select>
      </Field>
      {draft && (
        <>
          <div className="ad-form-row">
            <Field label="Name"><input className="ad-input focusable" value={name} onChange={(e) => setName(e.target.value)} /></Field>
            <Field label="Channel number" error={number && !numberOk ? (taken ? 'Another channel already uses this number.' : 'Use a whole number above zero.') : null}>
              <input className="ad-input focusable" inputMode="numeric" value={number} onChange={(e) => setNumber(e.target.value.replace(/\D/g, ''))} />
            </Field>
          </div>
          {draft.notes.length > 0 && <ul className="ad-warnings">{draft.notes.map((n, i) => <li key={i}>{n}</li>)}</ul>}
          <div className="ad-pills"><Pill>{CLASSIFICATION_OPTIONS.find((o) => o.value === draft.classification)?.label ?? draft.classification}</Pill><Pill tone="warn">Preview, not saved</Pill></div>
          <Timeline items={draft.preview} provisional />
          <details>
            <summary className="ad-link">Template</summary>
            <pre className="ad-code">{JSON.stringify(draft.template, null, 2)}</pre>
          </details>
        </>
      )}
    </Modal>
  );
}

/** Ask the model for a set of channels for this library; save the ones you like. */
export function SuggestLineup({ onClose }: { onClose: () => void }) {
  const channels = useChannels();
  const [count, setCount] = useState('6');
  const [items, setItems] = useState<LineupSuggestion[] | null>(null);
  const [saved, setSaved] = useState<Set<number>>(new Set());
  const ask = useSuggestLineup();
  const save = useSaveChannel();
  const first = nextNumber(channels.data ?? []);
  const add = (s: LineupSuggestion) => save.mutate({ body: { number: s.number, name: s.name, kind: 'ai', brief: s.brief, classification: s.classification, template: s.template, enabled: true } }, { onSuccess: () => setSaved((x) => new Set(x).add(s.number)) });
  return (
    <Modal
      wide
      title="Suggest a lineup"
      onClose={onClose}
      onSubmit={(e) => { e.preventDefault(); ask.mutate({ count: Math.max(1, Math.min(20, Number(count) || 6)), firstNumber: first }, { onSuccess: (r) => setItems(r.items) }); }}
      footer={<><button type="button" className="btn focusable" onClick={onClose}>Close</button><button type="submit" className="btn btn-primary focusable" disabled={ask.isPending}>{ask.isPending ? 'Thinking…' : items ? 'Suggest again' : 'Suggest channels'}</button></>}
    >
      <p className="ad-muted">The model looks at what is in your library and proposes channels. Nothing is saved until you add one.</p>
      <Field label="How many channels"><input className="ad-input focusable" inputMode="numeric" value={count} onChange={(e) => setCount(e.target.value.replace(/\D/g, ''))} /></Field>
      {items && (
        <div className="ch-suggest">
          {items.map((s) => (
            <article key={s.number}>
              <h3>{s.number} {s.name}</h3>
              <p>{s.brief}</p>
              <div className="ad-pills"><Pill>{CLASSIFICATION_OPTIONS.find((o) => o.value === s.classification)?.label ?? s.classification}</Pill></div>
              {s.notes.map((n, i) => <p key={i} className="ad-muted">{n}</p>)}
              <button type="button" className="btn btn-sm focusable" disabled={saved.has(s.number) || save.isPending} onClick={() => add(s)}>{saved.has(s.number) ? 'Added' : 'Add channel'}</button>
            </article>
          ))}
        </div>
      )}
    </Modal>
  );
}
