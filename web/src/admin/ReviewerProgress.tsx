import { Link } from 'react-router-dom';
import { fmtDateTime } from './format';
import { useReviewerStatus, type ReviewerStatus } from './ai';

const n = (v: number) => v.toLocaleString('en-US');

/** The one line about the AI match assistant's progress, from what the server counted. */
export function reviewerLine(s: ReviewerStatus): string {
  if (!s.enabled) return 'The AI match assistant is off.';
  const parts = [`AI checked ${n(s.checked)} of ${n(s.total)}`, `matched ${n(s.matched)}`, `${n(s.needYou)} need you`];
  if (s.toReview > 0) parts.push(`${n(s.toReview)} in To review`);
  return `${parts.join('; ')}.`;
}

/** What is holding the assistant back, if anything. */
export function reviewerNote(s: ReviewerStatus): string | null {
  if (!s.enabled) return null;
  if (s.capReached) return `It has stopped for this month: the $${(s.capUsd ?? 0).toFixed(2)} spending cap is used up.`;
  if (s.pace.waitingSecs > 0) return `Waiting ${s.pace.waitingSecs} seconds: the model's provider asked it to slow down.`;
  return null;
}

/** Shown on Review. Nothing is shown while the server cannot say (an older server). */
export function ReviewerProgress() {
  const q = useReviewerStatus();
  const s = q.data;
  if (!s) return null;
  const note = reviewerNote(s);
  return (
    <p className="ad-hint rv-scan" role="status">
      {reviewerLine(s)}
      {s.enabled && ` Spent $${s.spendUsd.toFixed(2)} this month${s.capUsd !== null ? ` of $${s.capUsd.toFixed(2)}` : ''}.`}
      {note ? ` ${note}` : ''}
      {s.enabled && s.lastRunAt ? ` Last pass ${fmtDateTime(s.lastRunAt)}.` : ''}{' '}
      <Link to="/admin/ai" className="ai-link">AI settings</Link>
    </p>
  );
}
