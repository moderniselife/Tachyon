import { useState, type FormEvent, type ReactNode } from 'react';
import { api } from '../../api/client';
import { IconLock, IconUnlock } from '../../components/Icons';
import { FIELD_LABELS, changedFields, draftErrors, draftOf, editableFields, planSave, useRereadNfo, useSaveEdit, type EditDraft, type EditField, type EditView } from '../edit';
import { useToast } from '../toast';
import { Field, Modal } from '../ui';
import { useQueryClient } from '@tanstack/react-query';
import { errorMessage } from '../api';

/** A lock button: a locked field is never overwritten by TMDB or a re-match. */
function Lock({ field, on, onToggle }: { field: EditField; on: boolean; onToggle: () => void }) {
  return (
    <button
      type="button"
      className={`ed-lock focusable ${on ? 'is-on' : ''}`}
      aria-pressed={on}
      aria-label={`${FIELD_LABELS[field]}: ${on ? 'locked, TMDB will not change it' : 'unlocked, TMDB may change it'}`}
      title={on ? 'Locked: TMDB will not change this. Click to unlock.' : 'Unlocked: TMDB may change this. Click to lock.'}
      onClick={onToggle}
    >
      {on ? <IconLock size={16} /> : <IconUnlock size={16} />}
    </button>
  );
}

/** Edit details: every editable field with its lock. Saving locks what you changed. */
export function EditDetailsDialog({ view, onClose }: { view: EditView; onClose: () => void }) {
  const [d, setD] = useState<EditDraft>(() => draftOf(view));
  const [lock, setLock] = useState<Partial<Record<EditField, boolean>>>({});
  const [busy, setBusy] = useState(false);
  const save = useSaveEdit(view.id);
  const reread = useRereadNfo(view.id);
  const toast = useToast();
  const qc = useQueryClient();
  const fields = new Set(editableFields(view.kind));
  const errors = draftErrors(d, view.kind);
  const changed = new Set(changedFields(view, d));
  const was = new Set(view.lockedFields);
  const locked = (f: EditField) => lock[f] ?? (was.has(f) || changed.has(f));
  const toggle = (f: EditField) => setLock((l) => ({ ...l, [f]: !locked(f) }));
  const set = (k: keyof EditDraft, v: string) => setD((x) => ({ ...x, [k]: v }));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (Object.keys(errors).length) return;
    const plan = planSave(view, d, Object.fromEntries([...fields].map((f) => [f, locked(f)])));
    if (Object.keys(plan.patch).length === 0 && plan.unlock.length === 0) return onClose();
    setBusy(true);
    try {
      if (Object.keys(plan.patch).length) await save.mutateAsync(plan.patch);
      if (plan.unlock.length) {
        await api.post(`/admin/titles/${view.id}/unlock`, { fields: plan.unlock });
        void qc.invalidateQueries({ queryKey: ['admin', 'edit'] });
        void qc.invalidateQueries({ queryKey: ['title'] });
      }
      onClose();
    } catch (err) {
      toast.error(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const row = (f: EditField, key: keyof EditDraft, input: ReactNode, hint?: ReactNode) =>
    fields.has(f) ? (
      <div className="ed-row" key={f}>
        <Field label={FIELD_LABELS[f]} hint={hint} error={errors[key]}>{input}</Field>
        <Lock field={f} on={locked(f)} onToggle={() => toggle(f)} />
      </div>
    ) : null;
  const text = (f: EditField, key: keyof EditDraft, opts: { hint?: ReactNode; inputMode?: 'numeric'; placeholder?: string } = {}) =>
    row(f, key, <input className="ad-input focusable" value={d[key]} inputMode={opts.inputMode} placeholder={opts.placeholder} onChange={(e) => set(key, e.target.value)} />, opts.hint);

  return (
    <Modal
      title={`Edit details: ${view.title}`}
      onClose={onClose}
      wide
      onSubmit={(e) => void submit(e)}
      footer={
        <>
          {view.kind === 'movie' || view.kind === 'show' ? (
            <button type="button" className="btn focusable ed-foot-left" disabled={reread.isPending} onClick={() => reread.mutate(undefined)}>Re-read NFO</button>
          ) : null}
          <button type="button" className="btn focusable" onClick={onClose}>Cancel</button>
          <button type="submit" className="btn btn-primary focusable" disabled={busy || Object.keys(errors).length > 0}>Save</button>
        </>
      }
    >
      <p className="ad-hint ed-note">Fields you change are locked, so TMDB and re-matching leave them alone. Click a lock to change that.{view.match.nfo ? ' Some values came from an NFO file.' : ''}</p>
      {text('title', 'title')}
      {text('sortTitle', 'sortTitle', { hint: 'How it sorts in lists. Empty follows the title.' })}
      {text('originalTitle', 'originalTitle')}
      {text('year', 'year', { inputMode: 'numeric' })}
      {row('overview', 'overview', <textarea className="ad-input ad-textarea ed-overview focusable" rows={5} value={d.overview} onChange={(e) => set('overview', e.target.value)} />)}
      {text('tagline', 'tagline')}
      {text('genres', 'genres', { hint: 'Separate with commas.' })}
      {text('contentRating', 'contentRating', { placeholder: 'PG-13, M, TV-MA' })}
      {text('studios', 'studios', { hint: 'Separate with commas.' })}
      {text('tmdbId', 'tmdbId', { inputMode: 'numeric', hint: 'To look a title up on TMDB, use Fix match instead.' })}
      {text('imdbId', 'imdbId', { placeholder: 'tt0133093' })}
      {text('tvdbId', 'tvdbId', { inputMode: 'numeric' })}
    </Modal>
  );
}
