import { describe, expect, it } from 'vitest';
import { decideResume, RESUME_MAX_TRIES } from './resumeAfterRestart';

const base = { endedByServer: false, warned: false, silentMs: 0, tries: 0, positionMs: 754_321.6 };

describe('decideResume', () => {
  it('waits while nothing is wrong', () => {
    expect(decideResume(base)).toEqual({ action: 'wait' });
    expect(decideResume({ ...base, silentMs: 60_000 })).toEqual({ action: 'wait' }); // slow, but no restart warning
    expect(decideResume({ ...base, warned: true, silentMs: 9_999 })).toEqual({ action: 'wait' });
  });
  it('starts a new session at the position when the server says the session ended', () => {
    expect(decideResume({ ...base, endedByServer: true })).toEqual({ action: 'restart', atMs: 754_322, delayMs: 0 });
  });
  it('starts a new session after 10 s of silence once a restart was announced', () => {
    expect(decideResume({ ...base, warned: true, silentMs: 10_000 })).toEqual({ action: 'restart', atMs: 754_322, delayMs: 0 });
  });
  it('backs off and gives up after four tries', () => {
    const delays = [0, 1, 2, 3].map((tries) => (decideResume({ ...base, endedByServer: true, tries }) as { delayMs: number }).delayMs);
    expect(delays).toEqual([0, 2000, 5000, 10000]);
    expect(decideResume({ ...base, endedByServer: true, tries: RESUME_MAX_TRIES })).toEqual({ action: 'give-up' });
  });
  it('never starts before the beginning', () => {
    expect(decideResume({ ...base, endedByServer: true, positionMs: -5 })).toEqual({ action: 'restart', atMs: 0, delayMs: 0 });
  });
});
