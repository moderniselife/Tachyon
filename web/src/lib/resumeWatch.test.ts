import { describe, expect, it } from 'vitest';
import { nextResumeAction } from './resumeWatch';

describe('nextResumeAction', () => {
  it('leaves a player that moves alone', () => expect(nextResumeAction(30, true, false)).toBe('wait'));
  it('nudges once after five seconds without moving', () => {
    expect(nextResumeAction(4, false, false)).toBe('wait');
    expect(nextResumeAction(5, false, false)).toBe('nudge');
    expect(nextResumeAction(6, false, true)).toBe('wait');
  });
  it('opens the stream again after twelve seconds', () => {
    expect(nextResumeAction(12, false, true)).toBe('reopen');
    expect(nextResumeAction(12, false, false)).toBe('reopen');
  });
});
