import { useState } from 'react';
import { Link } from 'react-router-dom';
import { usePageTitle } from '../../lib/usePageTitle';
import { REASONS, confidenceLabel, confidenceTone, proposalSummary } from '../../lib/ai';
import { useAudit, useDecide, useProposals, useScan, useScanStatus, type AuditItem, type Proposal, type ProposalStatus } from '../ai';
import { fmtDateTime } from '../format';
import { Async, Card, Empty, PageHeader, Pill } from '../ui';
import { NeedsMatch } from '../edit/NeedsMatch';
import { ReviewerProgress } from '../ReviewerProgress';
import { useReviewMatches } from '../edit';
import { CoursesReview, useCourseSuggestions } from '../CoursesReview';

type Tab = ProposalStatus | 'audit' | 'matches' | 'courses';

const TABS: { id: Tab; label: string }[] = [
  { id: 'matches', label: 'Needs a match' },
  { id: 'pending', label: 'To review' },
  { id: 'accepted', label: 'Applied' },
  { id: 'rejected', label: 'Dismissed' },
  { id: 'undone', label: 'Undone' },
  { id: 'courses', label: 'Courses' },
  { id: 'audit', label: 'History' },
];

function Row({ p }: { p: Proposal }) {
  const decide = useDecide();
  const busy = decide.isPending;
  const act = (action: 'accept' | 'reject' | 'undo') => decide.mutate({ id: p.id, action });
  return (
    <li className="rv-item">
      <div className="rv-main">
        <div className="rv-top">
          <Pill tone={confidenceTone(p.confidence)}>{confidenceLabel(p.confidence)}</Pill>
          <Pill>{REASONS[p.reason] ?? p.reason}</Pill>
          {p.auto && <Pill tone="accent" title="Applied automatically">Automatic</Pill>}
        </div>
        <code className="rv-path" title={p.path}>{p.path}</code>
        <p className="rv-current">
          Now: {p.current ? <>{p.current.name ?? 'Untitled'}{p.current.year ? ` (${p.current.year})` : ''}</> : 'not matched to anything'}
        </p>
        <p className="rv-suggest"><strong>{proposalSummary(p.proposal)}</strong></p>
        {p.explanation && <p className="rv-why">{p.explanation}</p>}
        {p.decidedAt && <p className="ad-muted rv-when">Decided {fmtDateTime(p.decidedAt)}</p>}
      </div>
      <div className="rv-actions">
        {p.status === 'pending' && (
          <>
            <button type="button" className="btn btn-primary btn-sm focusable" disabled={busy || p.proposal.action === 'none'} onClick={() => act('accept')} aria-label={`Accept: ${proposalSummary(p.proposal)}`}>Accept</button>
            <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => act('reject')} aria-label={`Reject the proposal for ${p.path}`}>Reject</button>
          </>
        )}
        {p.status === 'accepted' && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => act('undo')} aria-label={`Undo the change to ${p.path}`}>Undo</button>}
      </div>
    </li>
  );
}

function Queue({ status }: { status: ProposalStatus }) {
  const q = useProposals(status);
  return (
    <Async q={q}>
      {(d) =>
        d.items.length === 0 ? (
          <Empty>{status === 'pending' ? 'Nothing to review. Run a scan, or wait for the next automatic one.' : 'Nothing here yet.'}</Empty>
        ) : (
          <ul className="rv-list">{d.items.map((p) => <Row key={p.id} p={p} />)}</ul>
        )
      }
    </Async>
  );
}

const ACTIONS: Record<AuditItem['action'], string> = { accept: 'Accepted', 'auto-apply': 'Applied automatically', undo: 'Undone' };

function History() {
  const q = useAudit();
  return (
    <Async q={q}>
      {(d) =>
        d.items.length === 0 ? (
          <Empty>No changes have been made by the assistant.</Empty>
        ) : (
          <ul className="rv-list">
            {d.items.map((a) => (
              <li key={a.id} className="rv-item">
                <div className="rv-main">
                  <div className="rv-top"><Pill tone={a.action === 'undo' ? 'warn' : 'ok'}>{ACTIONS[a.action]}</Pill><span className="ad-muted">{fmtDateTime(a.at)}{a.actor ? ` by ${a.actor}` : ''}</span></div>
                  <code className="rv-path">{a.path ?? `file ${a.fileId}`}</code>
                  <p className="rv-current">Title {a.before.titleId ?? 'none'} to {a.after.titleId ?? 'none'}{a.after.created?.length ? `, created ${a.after.created.length}` : ''}{a.after.removed?.length ? `, removed ${a.after.removed.length}` : ''}</p>
                </div>
              </li>
            ))}
          </ul>
        )
      }
    </Async>
  );
}

export default function Review() {
  usePageTitle('Review');
  const [tab, setTab] = useState<Tab>('matches');
  const matches = useReviewMatches();
  const counts = useProposals('pending');
  const courses = useCourseSuggestions('pending');
  const scan = useScan();
  const status = useScanStatus();
  const running = !!status.data?.running;
  const last = status.data?.last;
  return (
    <>
      <PageHeader
        title="Review"
        subtitle="Titles that need a match, and files the assistant thinks are unmatched or in the wrong place. Nothing changes until you decide, unless auto-apply is on in the AI settings."
        actions={<button type="button" className="btn btn-primary focusable" disabled={scan.isPending || running} onClick={() => scan.mutate(undefined)}>{running ? 'Scanning...' : 'Scan now'}</button>}
      />
      {last && (
        <p className="ad-hint rv-scan" role="status">
          Last scan: looked at {last.reviewed}, queued {last.queued}{last.autoApplied ? `, applied ${last.autoApplied} automatically` : ''}{last.failed ? `, ${last.failed} failed` : ''}.{last.stopped ? ` Stopped early: ${last.stopped}.` : ''}
        </p>
      )}
      <ReviewerProgress />
      <Card pad={false}>
        <div className="rv-tabs" role="tablist" aria-label="Review queue">
          {TABS.map((t) => {
            const n = t.id === 'audit' ? null : t.id === 'matches' ? matches.data?.total : t.id === 'courses' ? courses.data?.counts.pending : counts.data?.counts[t.id];
            return (
              <button key={t.id} type="button" role="tab" aria-selected={tab === t.id} className={`rv-tab focusable ${tab === t.id ? 'is-on' : ''}`} onClick={() => setTab(t.id)}>
                {t.label}{n ? <span className="rv-count">{n}</span> : null}
              </button>
            );
          })}
        </div>
        <div role="tabpanel">{tab === 'matches' ? <NeedsMatch /> : tab === 'courses' ? <CoursesReview /> : tab === 'audit' ? <History /> : <Queue status={tab} />}</div>
      </Card>
      <p className="ad-hint"><Link to="/admin/ai" className="ai-link">AI settings</Link></p>
    </>
  );
}
