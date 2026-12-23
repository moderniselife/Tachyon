import { useState } from 'react';
import { Link } from 'react-router-dom';
import { reasonLabel, useDismissMatch, useReviewMatches, type ReviewItem } from '../edit';
import { Async, Empty, Pill } from '../ui';
import { FixMatchDialog } from './FixMatch';

function Row({ item, onFix }: { item: ReviewItem; onFix: () => void }) {
  const dismiss = useDismissMatch();
  return (
    <li className="rv-item">
      <div className="rv-main">
        <div className="rv-top">
          <Pill tone={item.reason === 'unmatched' ? 'warn' : 'muted'}>{reasonLabel(item.reason, item.confidence)}</Pill>
          <Pill>{item.kind === 'show' ? 'Show' : 'Movie'}</Pill>
        </div>
        <p className="rv-suggest">
          <Link to={`/title/${item.titleId}`} className="ai-link"><strong>{item.title}</strong></Link>
          {item.year ? ` (${item.year})` : ''}
        </p>
        {item.path && <code className="rv-path" title={item.path}>{item.path}</code>}
        {item.ai?.reason && (
          <p className="rv-why">
            AI{item.ai.guess ? ` thought “${item.ai.guess}”` : ' looked at this'}{item.ai.confidence != null ? ` (${Math.round(item.ai.confidence * 100)}% sure)` : ''} but did not apply it: {item.ai.reason}
          </p>
        )}
        <p className="rv-current">{item.files} {item.files === 1 ? 'file' : 'files'}{item.tmdbId ? `, now matched to TMDB ${item.tmdbId}` : ', not matched to anything'}</p>
      </div>
      <div className="rv-actions">
        <button type="button" className="btn btn-primary btn-sm focusable" onClick={onFix} aria-label={`Fix match for ${item.title}`}>Fix match</button>
        {item.reason === 'low-confidence' && (
          <button type="button" className="btn btn-sm focusable" disabled={dismiss.isPending} onClick={() => dismiss.mutate(item.titleId)} aria-label={`Keep the match for ${item.title}`}>Looks right</button>
        )}
        {item.reason === 'unmatched' && (
          <button type="button" className="btn btn-sm focusable" disabled={dismiss.isPending} onClick={() => dismiss.mutate(item.titleId)} aria-label={`Leave ${item.title} unmatched`}>Leave as is</button>
        )}
      </div>
    </li>
  );
}

/** Titles TMDB found nothing for, and automatic matches the matcher was unsure about. */
export function NeedsMatch() {
  const q = useReviewMatches();
  const [fixing, setFixing] = useState<ReviewItem | null>(null);
  return (
    <>
      <Async q={q}>
        {(d) => (
          <>
            {!d.tmdbConfigured && (
              <p className="ad-hint ed-note" role="status">
                TMDB is not set up, so titles are not matched automatically and the search in Fix match is unavailable. Add a key in <Link to="/admin/settings" className="ai-link">Settings</Link>. Titles you unmatch by hand, and titles you edit, still show up here.
              </p>
            )}
            {d.items.length === 0 ? (
              <Empty>Every title is matched, or you have looked at the ones that were not.</Empty>
            ) : (
              <ul className="rv-list">{d.items.map((i) => <Row key={i.titleId} item={i} onFix={() => setFixing(i)} />)}</ul>
            )}
          </>
        )}
      </Async>
      {fixing && <FixMatchDialog id={fixing.titleId} title={fixing.title} year={fixing.year} kind={fixing.kind} matched={fixing.tmdbId != null} onClose={() => setFixing(null)} />}
    </>
  );
}

