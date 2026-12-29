import { Link } from 'react-router-dom';

/** The card on Home that opens "Not sure what to watch?". */
export function WhatToWatchCard() {
  return (
    <Link to="/what-to-watch" className="wtw-card focusable">
      <span className="wtw-card-text">
        <strong>Not sure what to watch?</strong>
        <span>Answer a few quick questions and we’ll pick something for you.</span>
      </span>
      <span className="wtw-card-go" aria-hidden="true">Help me choose</span>
    </Link>
  );
}
