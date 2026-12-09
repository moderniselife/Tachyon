import { useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { ApiError } from '../api/client';
import { issueWhere, useComment, useDeleteIssue, useIssue, useIssueAction, useIssues, type Issue } from '../api/issues';
import { useRequestsMe } from '../api/requests';
import { ago } from '../lib/requestFlow';
import { usePageTitle } from '../lib/usePageTitle';

function Detail({ id, onGone }: { id: string; onGone: () => void }) {
  const q = useIssue(id);
  const comment = useComment();
  const action = useIssueAction();
  const del = useDeleteIssue();
  const [text, setText] = useState('');
  const [error, setError] = useState<string | null>(null);
  const fail = (e: unknown) => setError(e instanceof ApiError ? e.message : 'That didn’t work.');
  if (q.isError) return <p className="empty" role="alert">Couldn’t open this issue.</p>;
  const i = q.data;
  if (!i) return <p className="search-note" role="status">Loading…</p>;
  return (
    <div className="issue-detail glass-thick">
      <header>
        <h3>{i.title}{issueWhere(i) ? ` · ${issueWhere(i)}` : ''}</h3>
        <span className="req-meta">{i.kindLabel} · reported by {i.reportedBy} · {ago(i.createdAt)}</span>
      </header>
      <ul className="issue-thread">
        {i.thread.map((c) => (
          <li key={c.id} className={c.mine ? 'is-mine' : ''}>
            <strong>{c.user ?? 'Someone'}</strong> <span className="req-meta">{ago(c.createdAt)}</span>
            <p>{c.message}</p>
          </li>
        ))}
      </ul>
      <form
        className="issue-reply"
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) comment.mutate({ id, message: text.trim() }, { onSuccess: () => setText(''), onError: fail });
        }}
      >
        <label className="sr-only" htmlFor="issue-reply">Add a comment</label>
        <input id="issue-reply" className="input" placeholder="Add a comment" value={text} onChange={(e) => setText(e.target.value)} maxLength={2000} />
        <button type="submit" className="btn btn-sm focusable" disabled={comment.isPending || !text.trim()}>Comment</button>
      </form>
      <div className="issue-form-actions">
        {i.status === 'open' ? (
          <button type="button" className="btn btn-sm btn-primary focusable" disabled={action.isPending} onClick={() => action.mutate({ id, action: 'resolve' }, { onError: fail })}>{i.canManage ? 'Resolve' : 'Close issue'}</button>
        ) : (
          <button type="button" className="btn btn-sm focusable" disabled={action.isPending} onClick={() => action.mutate({ id, action: 'reopen' }, { onError: fail })}>Reopen</button>
        )}
        {i.titleId && <Link className="btn btn-sm focusable" to={`/title/${i.titleId}`}>Open title</Link>}
        {i.canManage && <button type="button" className="btn btn-sm focusable" disabled={del.isPending} onClick={() => del.mutate(id, { onSuccess: onGone, onError: fail })}>Delete</button>}
        {error && <span className="req-error" role="alert">{error}</span>}
      </div>
    </div>
  );
}

function Row({ i, open, onOpen }: { i: Issue; open: boolean; onOpen: () => void }) {
  return (
    <li className={`issue-row ${open ? 'is-open' : ''}`}>
      <button type="button" className="issue-row-main focusable" aria-expanded={open} onClick={onOpen}>
        <strong>{i.title}{issueWhere(i) ? ` · ${issueWhere(i)}` : ''}</strong>
        <span className="req-meta">{[i.kindLabel, `by ${i.reportedBy}`, `${i.comments} ${i.comments === 1 ? 'comment' : 'comments'}`, ago(i.updatedAt)].join(' · ')}</span>
      </button>
      <span className={`chip is-static ${i.status === 'open' ? 'req-pending' : 'req-available'}`}>{i.status === 'open' ? 'Open' : 'Resolved'}</span>
    </li>
  );
}

/** Reported problems: yours, or everyone's for people who manage issues. */
export default function Issues() {
  usePageTitle('Issues');
  const me = useRequestsMe();
  const [params, setParams] = useSearchParams();
  const [status, setStatus] = useState<'open' | 'resolved'>('open');
  const manage = !!me.data?.canManageIssues;
  const list = useIssues(manage ? 'all' : 'mine', status);
  const open = params.get('open');
  const items = list.data?.items ?? [];
  return (
    <div className="search-page">
      <header className="lib-head"><div className="lib-title"><h1>Issues</h1></div></header>
      <div className="issue-tabs" role="tablist" aria-label="Issue status">
        {(['open', 'resolved'] as const).map((s) => (
          <button key={s} type="button" role="tab" aria-selected={status === s} className={`chip focusable ${status === s ? 'is-on' : ''}`} onClick={() => setStatus(s)}>{s === 'open' ? 'Open' : 'Resolved'}</button>
        ))}
      </div>
      {list.isError && <p className="empty" role="alert">Couldn’t load issues.</p>}
      {list.data && items.length === 0 && <p className="empty">{status === 'open' ? 'No open issues.' : 'Nothing resolved yet.'} To report a problem, open a title and choose Report an issue.</p>}
      <ul className="issue-list">
        {items.map((i) => (
          <div key={i.id}>
            <Row i={i} open={open === i.id} onOpen={() => setParams(open === i.id ? {} : { open: i.id }, { replace: true })} />
            {open === i.id && <Detail id={i.id} onGone={() => setParams({}, { replace: true })} />}
          </div>
        ))}
      </ul>
    </div>
  );
}
