import { useState } from 'react';
import { ApiError } from '../api/client';
import { issueKinds, useReportIssue, type IssueKind } from '../api/issues';
import { useRequestsMe } from '../api/requests';

/** "Report an issue" on a title or episode page: what's wrong, and a comment for the admins. */
export function ReportIssue({ titleId, label }: { titleId: string; label?: string }) {
  const me = useRequestsMe();
  const report = useReportIssue();
  const [open, setOpen] = useState(false);
  const [kind, setKind] = useState<IssueKind>('video');
  const [message, setMessage] = useState('');
  if (!me.data?.canReportIssues) return null;
  if (!open) {
    return <button type="button" className="btn focusable" onClick={() => { report.reset(); setOpen(true); }}>Report an issue</button>;
  }
  if (report.isSuccess) {
    return (
      <span className="issue-done" role="status">
        Thanks, your report was sent. <button type="button" className="missing-link" onClick={() => { setOpen(false); setMessage(''); }}>Close</button>
      </span>
    );
  }
  const error = report.error instanceof ApiError ? report.error.message : report.isError ? 'That didn’t send.' : null;
  return (
    <form
      className="issue-form glass-thick"
      aria-label={label ?? 'Report an issue'}
      onSubmit={(e) => {
        e.preventDefault();
        if (message.trim()) report.mutate({ titleId, kind, message: message.trim() });
      }}
    >
      <fieldset className="issue-kinds">
        <legend>What’s wrong?</legend>
        {issueKinds.map((k) => (
          <label key={k.kind} className={`chip ${kind === k.kind ? 'is-on' : ''}`}>
            <input type="radio" name="issue-kind" className="sr-only" checked={kind === k.kind} onChange={() => setKind(k.kind)} />
            {k.label}
          </label>
        ))}
      </fieldset>
      <label className="sr-only" htmlFor="issue-msg">Describe the problem</label>
      <textarea id="issue-msg" className="input" rows={3} maxLength={2000} placeholder="Describe the problem" value={message} onChange={(e) => setMessage(e.target.value)} autoFocus />
      {error && <span className="req-error" role="alert">{error}</span>}
      <div className="issue-form-actions">
        <button type="submit" className="btn btn-primary focusable" disabled={report.isPending || !message.trim()}>{report.isPending ? 'Sending…' : 'Send report'}</button>
        <button type="button" className="btn focusable" onClick={() => setOpen(false)}>Cancel</button>
      </div>
    </form>
  );
}
