import { useState } from 'react';
import { ApiError } from '../api/client';
import { issueKinds, useIssueProblems, useReportIssue } from '../api/issues';
import { useRequestsMe } from '../api/requests';

/** What a report can be about on this page: the film, an episode, a season or the whole show. */
export interface IssueTarget { id: string; label: string }

/** "Report a problem" on a title, season or episode page: pick what's wrong from a list, add a
 *  comment if it needs one, and the admins hear about it. */
export function ReportIssue({ targets }: { targets: IssueTarget[] }) {
  const me = useRequestsMe();
  const report = useReportIssue();
  const [open, setOpen] = useState(false);
  const problems = useIssueProblems(open);
  const [target, setTarget] = useState(0);
  const [problem, setProblem] = useState<string | null>(null);
  const [message, setMessage] = useState('');
  if (!me.data?.canReportIssues || targets.length === 0) return null;
  const close = () => { setOpen(false); setProblem(null); setMessage(''); report.reset(); };
  if (!open) {
    return <button type="button" className="btn focusable" onClick={() => { report.reset(); setTarget(0); setOpen(true); }}>Report a problem</button>;
  }
  if (report.isSuccess) {
    return (
      <span className="issue-done" role="status">
        Thanks, your report was sent. <button type="button" className="missing-link" onClick={close}>Close</button>
      </span>
    );
  }
  const picked = problems.data?.items.find((p) => p.key === problem);
  // "Something else" needs a few words; the rest say enough on their own
  const needsWords = !picked || picked.key === 'other';
  const canSend = !!picked && (!needsWords || message.trim().length > 0);
  const t = targets[Math.min(target, targets.length - 1)];
  const error = report.error instanceof ApiError ? report.error.message : report.isError ? 'That didn’t send.' : null;
  return (
    <form
      className="issue-form glass-thick"
      aria-label="Report a problem"
      onSubmit={(e) => {
        e.preventDefault();
        if (canSend && picked) report.mutate({ titleId: t.id, problem: picked.key, message: message.trim() || undefined });
      }}
    >
      {targets.length > 1 && (
        <fieldset className="issue-kinds">
          <legend>With</legend>
          {targets.map((x, i) => (
            <label key={x.id} className={`chip ${i === target ? 'is-on' : ''}`}>
              <input type="radio" name="issue-target" className="sr-only" checked={i === target} onChange={() => setTarget(i)} />
              {x.label}
            </label>
          ))}
        </fieldset>
      )}
      {problems.isLoading && <span className="search-status">Loading…</span>}
      {issueKinds.map((k) => {
        const items = problems.data?.items.filter((p) => p.kind === k.kind) ?? [];
        if (items.length === 0) return null;
        return (
          <fieldset key={k.kind} className="issue-kinds">
            <legend>{k.label}</legend>
            {items.map((p) => (
              <label key={p.key} className={`chip ${problem === p.key ? 'is-on' : ''}`}>
                <input type="radio" name="issue-problem" className="sr-only" checked={problem === p.key} onChange={() => setProblem(p.key)} />
                {p.label}
              </label>
            ))}
          </fieldset>
        );
      })}
      <label className="sr-only" htmlFor="issue-msg">Anything else to add</label>
      <textarea
        id="issue-msg" className="input" rows={2} maxLength={2000}
        placeholder={needsWords ? 'Describe the problem' : 'Anything else to add (optional)'}
        value={message} onChange={(e) => setMessage(e.target.value)}
      />
      {error && <span className="req-error" role="alert">{error}</span>}
      <div className="issue-form-actions">
        <button type="submit" className="btn btn-primary focusable" disabled={report.isPending || !canSend}>{report.isPending ? 'Sending…' : 'Send report'}</button>
        <button type="button" className="btn focusable" onClick={close}>Cancel</button>
      </div>
    </form>
  );
}
