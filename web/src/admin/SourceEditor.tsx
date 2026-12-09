import { useState } from 'react';
import './config.css';
import { useEditSource, useRestartServer, type SourceEditResult } from './api';
import { buildPatch, draftErrors, fieldError, initialDraft, TUNING_FIELDS, type SourceDraft, type TuningKey } from './sourceEdit';
import { Field, Modal, Pill } from './ui';
import type { AdminSource } from './types';

/** The edit sheet for one source: its request budget and other limits, and for sources added in the web app its address and sign-in. */
export function SourceEditor({ source, onClose }: { source: AdminSource; onClose: () => void }) {
  const [draft, setDraft] = useState<SourceDraft>(() => initialDraft(source));
  const [show, setShow] = useState(false);
  const [done, setDone] = useState<SourceEditResult | null>(null);
  const save = useEditSource();
  const restart = useRestartServer();
  const errors = draftErrors(source, draft);
  const patch = buildPatch(source, draft);
  const dirty = Object.keys(patch).length > 0;
  const setNum = (k: TuningKey, v: string) => setDraft((d) => ({ ...d, tuning: { ...d.tuning, [k]: v } }));

  const submit = () => {
    setShow(true);
    if (!dirty || Object.keys(errors).length) return;
    save.mutate({ name: source.name, patch }, { onSuccess: (r) => (r.restartRequired.length ? setDone(r) : onClose()) });
  };

  if (done) {
    return (
      <Modal title={`${source.name} saved`} onClose={onClose} footer={<button type="button" className="btn btn-primary focusable" onClick={onClose}>Done</button>}>
        <p>Your changes are saved. {done.appliedNow ? 'Some apply right now.' : ''} These apply after Tachyon restarts: {done.restartRequired.join(', ')}.</p>
        {done.canRestart ? (
          <button type="button" className="btn focusable" disabled={restart.isPending} onClick={() => restart.mutate(undefined, { onSuccess: onClose })}>{restart.isPending ? 'Restarting…' : 'Restart now'}</button>
        ) : (
          <p className="ad-hint">This server is not running under systemd or Docker, so restart it yourself.</p>
        )}
      </Modal>
    );
  }

  return (
    <Modal
      title={`Edit ${source.name}`}
      wide
      onClose={onClose}
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button type="submit" className="btn btn-primary focusable" disabled={!dirty || save.isPending}>{save.isPending ? 'Saving…' : 'Save changes'}</button>
        </>
      }
    >
      <div className="cf-sheet">
        <section className="cf-section" aria-label="Limits">
          <h3>Limits</h3>
          {TUNING_FIELDS.map((f) => {
            const t = source.tuning[f.key];
            const err = show ? errors[f.key] ?? null : fieldError(f, draft.tuning[f.key]);
            const hasDefault = t.default !== null;
            return (
              <Field key={f.key} label={f.label} hint={f.help} error={show || draft.tuning[f.key] ? err : null}>
                <div className="cf-num">
                  <input className="ad-input" inputMode="decimal" value={draft.tuning[f.key]} placeholder={f.blank} onChange={(e) => setNum(f.key, e.target.value)} spellCheck={false} />
                  <span className="ad-hint">{f.unit}</span>
                  {t.overridden && (
                    <button type="button" className="btn btn-sm focusable" onClick={() => setNum(f.key, hasDefault ? String(t.default) : '')} aria-label={`Reset ${f.label} to the config file value`}>
                      Reset
                    </button>
                  )}
                </div>
                <p className="ad-hint cf-default">
                  {source.webAdded ? 'Added with' : 'Config file'}: <span className="ad-mono">{hasDefault ? String(t.default) : f.blank}</span>
                  {' · '}
                  <Pill tone={f.live ? 'ok' : 'warn'}>{f.live ? 'Applies right away' : 'Applies after restart'}</Pill>
                </p>
                {f.key === 'requestsPerMinute' && (
                  <p className="ad-hint">
                    {source.learnedRequestsPerMinute
                      ? `Learned from the provider: it pushed back, so Tachyon keeps to ${source.learnedRequestsPerMinute} a minute and edges up again after quiet spells. A number here is a ceiling.`
                      : 'With no number, Tachyon learns the limit itself: when the provider says it is busy, it slows to below what was too much.'}
                  </p>
                )}
              </Field>
            );
          })}
        </section>
        {source.webAdded && source.kind === 'http' ? (
          <section className="cf-section" aria-label="Address and sign-in">
            <h3>Address and sign-in</h3>
            <p className="ad-hint">Changes here apply after Tachyon restarts.</p>
            <Field label="Address" hint="Where files are fetched from, for example https://dav.example.com/media." error={show ? errors.baseUrl : null}>
              <input className="ad-input" value={draft.baseUrl} onChange={(e) => setDraft((d) => ({ ...d, baseUrl: e.target.value }))} spellCheck={false} />
            </Field>
            <Field label="Username" hint="Leave empty if the source needs no sign-in.">
              <input className="ad-input" value={draft.user} onChange={(e) => setDraft((d) => ({ ...d, user: e.target.value }))} autoComplete="off" spellCheck={false} />
            </Field>
            <Field label="Password" hint={source.hasAuth ? 'A password is saved and is never shown. Type a new one to replace it.' : 'Saved on the server and never shown again.'}>
              <input className="ad-input" type="password" value={draft.password} disabled={draft.clearPassword} onChange={(e) => setDraft((d) => ({ ...d, password: e.target.value }))} autoComplete="new-password" />
            </Field>
            {source.hasAuth && (
              <label className="cf-check">
                <input type="checkbox" checked={draft.clearPassword} onChange={(e) => setDraft((d) => ({ ...d, clearPassword: e.target.checked, password: '' }))} /> Remove the saved password
              </label>
            )}
          </section>
        ) : (
          <p className="ad-hint">{source.kind === 'http' ? 'The address and sign-in of a source from the config file are changed in tachyon.toml.' : 'A local source’s folder is changed in tachyon.toml.'}</p>
        )}
      </div>
    </Modal>
  );
}
