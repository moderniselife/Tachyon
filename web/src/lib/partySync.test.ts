import { describe, expect, it } from 'vitest';
import { partyStep } from './partySync';

const party = { titleId: 't1', playing: true, positionNowMs: 60_000, version: 4 };

describe('partyStep', () => {
  it('joins at the party\'s place and plays', () => {
    expect(partyStep(party, { titleId: 't1', positionMs: 0, paused: true }, null, null, 100)).toEqual({ seekMs: 60_100, play: true });
  });

  it('leaves a player that is in step alone', () => {
    expect(partyStep(party, { titleId: 't1', positionMs: 61_500, paused: false }, 4, 't1')).toEqual({});
  });

  it('catches up a player that drifted', () => {
    expect(partyStep(party, { titleId: 't1', positionMs: 52_000, paused: false }, 4, 't1')).toEqual({ seekMs: 60_000 });
  });

  it('follows a pause or a seek someone else made', () => {
    const paused = { ...party, playing: false, positionNowMs: 90_000, version: 5 };
    expect(partyStep(paused, { titleId: 't1', positionMs: 61_000, paused: false }, 4, 't1')).toEqual({ seekMs: 90_000, play: false });
  });

  it('opens the episode the party moved on to', () => {
    expect(partyStep({ ...party, titleId: 't2', version: 5 }, { titleId: 't1', positionMs: 0, paused: false }, 4, 't1')).toEqual({ open: 't2' });
  });

  it('tells the party when this player moved on first', () => {
    expect(partyStep(party, { titleId: 't2', positionMs: 0, paused: false }, 4, 't1')).toEqual({ announce: true });
  });
});
