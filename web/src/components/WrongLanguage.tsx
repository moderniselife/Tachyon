import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api, ApiError } from '../api/client';

export interface WrongLanguageTarget {
  id: string;
  /** "this film", "this episode", "season 2", "the whole show" */
  label: string;
}

interface MarkResult {
  marked: number;
  hidden: boolean;
  request: { made: boolean; status?: string; why?: string } | null;
}

/** What happened, in a sentence. */
export function wrongLanguageSummary(r: MarkResult, label: string): string {
  const what = r.marked === 0 ? `Nothing in ${label} was available to mark.` : `Marked ${label} as the wrong language${r.hidden ? ' and hid it' : ''}.`;
  if (!r.request) return what;
  if (r.request.made) return `${what} ${r.request.status === 'pending' ? 'The English version was requested and is waiting for approval.' : 'The English version was requested.'}`;
  return `${what} ${r.request.why ?? 'It could not be requested.'}`;
}

/**
 * "Wrong language" on a title page: marks the film, episode, season or show's copies as being in
 * the wrong language (hidden until a copy in your language arrives) and asks for the English
 * version through requests.
 */
export function WrongLanguage({ targets }: { targets: WrongLanguageTarget[] }) {
  const qc = useQueryClient();
  const [open, setOpen] = useState(false);
  const [pick, setPick] = useState(0);
  const [ask, setAsk] = useState(true);
  const target = targets[Math.min(pick, targets.length - 1)];
  const mark = useMutation({
    mutationFn: () => api.post<MarkResult>(`/titles/${encodeURIComponent(target.id)}/wrong-language`, { request: ask }),
    onSuccess: () => qc.invalidateQueries(),
  });
  const undo = useMutation({
    mutationFn: () => api.del(`/titles/${encodeURIComponent(target.id)}/wrong-language`),
    onSuccess: () => { mark.reset(); setOpen(false); qc.invalidateQueries(); },
  });
  if (targets.length === 0) return null;
  if (!open) {
    return <button type="button" className="btn focusable" onClick={() => { mark.reset(); setOpen(true); }}>Wrong language</button>;
  }
  if (mark.isSuccess) {
    return (
      <span className="issue-done" role="status">
        {wrongLanguageSummary(mark.data, target.label)}{' '}
        <button type="button" className="missing-link" disabled={undo.isPending} onClick={() => undo.mutate()}>Undo</button>{' '}
        <button type="button" className="missing-link" onClick={() => setOpen(false)}>Close</button>
      </span>
    );
  }
  const error = mark.error instanceof ApiError ? mark.error.message : mark.isError ? 'That didn’t work.' : null;
  return (
    <form className="issue-form glass-thick" aria-label="Wrong language" onSubmit={(e) => { e.preventDefault(); mark.mutate(); }}>
      {targets.length > 1 && (
        <fieldset className="issue-kinds">
          <legend>Which part is in the wrong language?</legend>
          {targets.map((t, i) => (
            <label key={t.id} className={`chip ${i === pick ? 'is-on' : ''}`}>
              <input type="radio" name="wrong-lang-scope" className="sr-only" checked={i === pick} onChange={() => setPick(i)} />
              {t.label.charAt(0).toUpperCase() + t.label.slice(1)}
            </label>
          ))}
        </fieldset>
      )}
      <p className="set-note">It will be hidden for everyone until a copy in your language arrives.</p>
      <label className="set-row">
        <input type="checkbox" checked={ask} onChange={(e) => setAsk(e.target.checked)} />
        Ask for the English version
      </label>
      {error && <span className="req-error" role="alert">{error}</span>}
      <div className="issue-form-actions">
        <button type="submit" className="btn btn-primary focusable" disabled={mark.isPending}>{mark.isPending ? 'Marking…' : 'Mark as wrong language'}</button>
        <button type="button" className="btn focusable" onClick={() => setOpen(false)}>Cancel</button>
      </div>
    </form>
  );
}
