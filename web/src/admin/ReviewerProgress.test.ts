import { describe, expect, it } from 'vitest';
import type { ReviewerStatus } from './ai';
import { reviewerLine, reviewerNote } from './ReviewerProgress';

const base: ReviewerStatus = {
  enabled: true, threshold: 0.85, checked: 1200, total: 4300, matched: 950, needYou: 250, toReview: 0, proposalsApplied: 0,
  lastRunAt: null, lastResult: null, spendUsd: 3.4, capUsd: 10, capReached: false,
  pace: { parallel: 4, inFlight: 2, waitingSecs: 0, pushedBack: 0 },
};

describe('the match assistant line on Review', () => {
  it('says how far it got and what is left for you', () => {
    expect(reviewerLine(base)).toBe('AI checked 1,200 of 4,300; matched 950; 250 need you.');
    expect(reviewerLine({ ...base, toReview: 12 })).toBe('AI checked 1,200 of 4,300; matched 950; 250 need you; 12 in To review.');
    expect(reviewerLine({ ...base, enabled: false })).toBe('The AI match assistant is off.');
  });

  it('says what holds it back', () => {
    expect(reviewerNote(base)).toBeNull();
    expect(reviewerNote({ ...base, capReached: true })).toContain('$10.00 spending cap is used up');
    expect(reviewerNote({ ...base, pace: { ...base.pace, waitingSecs: 20 } })).toContain('20 seconds');
  });
});
