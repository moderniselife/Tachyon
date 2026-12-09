import { useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { usePageTitle } from '../../lib/usePageTitle';
import { Async, Card, Check, Field, PageHeader, Pill, Toggle } from '../ui';
import { useChannels, useFillerLists, useSaveChannel } from '../channelsApi';
import { CLASSIFICATION_OPTIONS, KIND_OPTIONS, emptyForm, fitSize, formBody, formFromChannel, nextNumber, validateForm, type AdminChannel, type ChannelForm, type ChannelKind, type Classification } from '../channels';
import { ChannelLogo } from './Channels';
import { ChannelSchedule } from './ChannelSchedule';
import '../channels.css';

/** Shrink an uploaded image into a small data URL, so it can be kept as the logo. */
async function logoFromFile(file: File): Promise<string> {
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise<HTMLImageElement>((ok, bad) => { const i = new Image(); i.onload = () => ok(i); i.onerror = () => bad(new Error('That file is not an image.')); i.src = url; });
    const { w, h } = fitSize(img.naturalWidth || 256, img.naturalHeight || 256);
    const canvas = document.createElement('canvas');
    canvas.width = w;
    canvas.height = h;
    canvas.getContext('2d')?.drawImage(img, 0, 0, w, h);
    return canvas.toDataURL('image/png');
  } finally {
    URL.revokeObjectURL(url);
  }
}

function Editor({ channel, all }: { channel?: AdminChannel; all: AdminChannel[] }) {
  const nav = useNavigate();
  const fillers = useFillerLists();
  const save = useSaveChannel();
  const [form, setForm] = useState<ChannelForm>(() => (channel ? formFromChannel(channel) : emptyForm(nextNumber(all))));
  const [tried, setTried] = useState(false);
  const [logoError, setLogoError] = useState<string | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const set = <K extends keyof ChannelForm>(k: K, v: ChannelForm[K]) => setForm((f) => ({ ...f, [k]: v }));
  const errors = validateForm(form, all, channel?.id);
  const bad = Object.keys(errors).length > 0;
  const shown = (k: keyof typeof errors) => (tried ? errors[k] ?? null : null);
  const hint = KIND_OPTIONS.find((o) => o.value === form.kind)?.hint;
  const lineup = Array.isArray(channel?.config.lineup) ? (channel?.config.lineup as unknown[]).length : 0;

  return (
    <form
      className="ad-stack"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        setTried(true);
        if (bad) return;
        save.mutate({ id: channel?.id, body: formBody(form, channel) }, { onSuccess: (c) => { if (!channel) nav(`/admin/channels/${c.id}`, { replace: true }); } });
      }}
    >
      <Card title="Channel">
        <div className="ad-form-row">
          <Field label="Number" error={shown('number')}><input className="ad-input focusable" inputMode="numeric" value={form.number} onChange={(e) => set('number', e.target.value.replace(/\D/g, ''))} /></Field>
          <Field label="Name" error={shown('name')}><input className="ad-input focusable" value={form.name} onChange={(e) => set('name', e.target.value)} /></Field>
        </div>
        <div className="ad-form-row">
          <Field label="Group" hint="Optional. Channels with the same group sit together in the guide."><input className="ad-input focusable" value={form.groupTitle} onChange={(e) => set('groupTitle', e.target.value)} /></Field>
          <Field label="Logo address" error={shown('logo') ?? logoError} hint="An http(s) address, or upload an image below.">
            <input className="ad-input focusable" value={form.logo.startsWith('data:') ? 'Uploaded image' : form.logo} disabled={form.logo.startsWith('data:')} onChange={(e) => set('logo', e.target.value)} spellCheck={false} />
          </Field>
        </div>
        <div className="ch-logo-row">
          <ChannelLogo c={{ logo: form.logo || null, name: form.name || '?' }} />
          <input ref={file} type="file" accept="image/*" hidden onChange={async (e) => { const f = e.target.files?.[0]; setLogoError(null); if (f) { try { set('logo', await logoFromFile(f)); } catch (x) { setLogoError(x instanceof Error ? x.message : 'Could not read that image.'); } } e.target.value = ''; }} />
          <button type="button" className="btn btn-sm focusable" onClick={() => file.current?.click()}>Upload logo</button>
          {form.logo && <button type="button" className="btn btn-sm focusable" onClick={() => set('logo', '')}>Remove logo</button>}
        </div>
      </Card>

      <Card title="Programming">
        <div className="ad-form-row">
          <Field label="Kind" hint={hint}>
            <select className="ad-input" value={form.kind} onChange={(e) => set('kind', e.target.value as ChannelKind)} disabled={channel?.kind === 'manual'}>
              {KIND_OPTIONS.filter((o) => o.value !== 'manual' || channel?.kind === 'manual').map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
            </select>
          </Field>
          <Field label="Classification policy" hint={CLASSIFICATION_OPTIONS.find((o) => o.value === form.classification)?.hint}>
            <select className="ad-input" value={form.classification} onChange={(e) => set('classification', e.target.value as Classification)}>
              {CLASSIFICATION_OPTIONS.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
            </select>
          </Field>
        </div>
        {form.kind === 'single-show' && <Field label="Show" error={shown('show')} hint="The title as it appears in your library."><input className="ad-input focusable" value={form.show} onChange={(e) => set('show', e.target.value)} /></Field>}
        {form.kind === 'ai' && <Field label="Brief" error={shown('brief')} hint="What the model programmes this channel from. Use Create with AI on the channels page to draft a template from it."><textarea className="ad-input ad-textarea focusable" rows={3} value={form.brief} onChange={(e) => set('brief', e.target.value)} /></Field>}
        {(form.kind === 'syndicate-template' || form.kind === 'ai') && (
          <Field label="Template" error={shown('templateJson')} hint="Slots and pools as JSON, the same shape as a Syndicate channel.">
            <textarea className="ad-input ad-textarea focusable" rows={14} value={form.templateJson} onChange={(e) => set('templateJson', e.target.value)} spellCheck={false} />
          </Field>
        )}
        {form.kind === 'manual' && <p className="ad-muted">This channel repeats a fixed lineup of {lineup.toLocaleString('en-US')} items{channel?.origin === 'tunarr' ? ', imported from Tunarr. Import again to refresh it' : ''}.</p>}
      </Card>

      <Card title="Filler and sharing">
        <Async q={fillers}>
          {(lists) => lists.length === 0 ? <p className="ad-muted">No filler lists yet. Importing from Tunarr brings its filler lists across.</p> : (
            <fieldset className="ad-fieldset">
              <legend>Filler lists</legend>
              <div className="ch-checks">
                {lists.map((l) => <Check key={l.id} checked={form.fillerListIds.includes(l.id)} onChange={(on) => set('fillerListIds', on ? [...form.fillerListIds, l.id] : form.fillerListIds.filter((x) => x !== l.id))}>{l.name} <span className="ad-muted">({l.items})</span></Check>)}
              </div>
              <span className="ad-hint">Played in gaps between programmes.</span>
            </fieldset>
          )}
        </Async>
        <Toggle checked={form.allowFriendServers} onChange={(v) => set('allowFriendServers', v)} label="Allow friends’ servers" description="Programmes that only a friend’s Plex server has may air on this channel. Without this they are skipped." />
        <Toggle checked={form.enabled} onChange={(v) => set('enabled', v)} label="Enabled" description="Turn off to take the channel off the guide without deleting it." />
      </Card>

      <div className="ad-form-actions">
        <button type="submit" className="btn btn-primary focusable" disabled={save.isPending}>{save.isPending ? 'Saving…' : channel ? 'Save changes' : 'Create channel'}</button>
        <Link to="/admin/channels" className="btn focusable">Back to channels</Link>
        {tried && bad && <span className="ad-err" role="alert">Fix the highlighted fields first.</span>}
      </div>
    </form>
  );
}

export default function ChannelEdit() {
  const { id } = useParams();
  const q = useChannels();
  const isNew = id === 'new';
  const channel = q.data?.find((c) => String(c.id) === id);
  usePageTitle(isNew ? 'New channel' : channel ? channel.name : 'Channel');
  return (
    <div className="ad-stack">
      <PageHeader
        title={isNew ? 'New channel' : channel ? `${channel.number} ${channel.name}` : 'Channel'}
        subtitle={<Link to="/admin/channels" className="ad-link">Channels</Link>}
        actions={channel && (channel.enabled ? <Pill tone={channel.active ? 'ok' : 'warn'}>{channel.active ? 'On the guide' : 'Nothing to play yet'}</Pill> : <Pill>Off</Pill>)}
      />
      <Async q={q}>
        {(all) => {
          if (!isNew && !channel) return <p className="ad-muted">That channel no longer exists.</p>;
          return (
            <>
              <Editor key={channel?.id ?? 'new'} channel={channel} all={all} />
              {channel && <ChannelSchedule id={channel.id} />}
            </>
          );
        }}
      </Async>
    </div>
  );
}
