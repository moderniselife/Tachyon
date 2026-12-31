import { beforeEach, describe, expect, it } from 'vitest';
import { SleepTimer, StillWatching, STILL_CHOICES, STILL_DEFAULT, loadStillSettings, looksLikeHostInteraction, saveStillAsk, saveStillLimit, sleepChoiceLabel, validStillLimit } from './sleepAndWatch';

describe('SleepTimer', () => {
  it('off never fires', () => {
    let t = 0;
    const s = new SleepTimer(() => t);
    t += 10 * 3_600_000;
    expect(s.due()).toBe(false);
    expect(s.stopsAtEnd()).toBe(false);
    expect(s.label()).toBeNull();
  });
  it('a timed choice fires after its minutes', () => {
    let t = 1000;
    const s = new SleepTimer(() => t);
    s.set(15);
    t += 14 * 60_000;
    expect(s.due()).toBe(false);
    expect(s.minutesLeft()).toBe(1);
    t += 60_000;
    expect(s.due()).toBe(true);
    expect(s.stopsAtEnd()).toBe(true);
  });
  it('after this episode only stops at the end', () => {
    let t = 0;
    const s = new SleepTimer(() => t);
    s.set('end');
    t += 5 * 3_600_000;
    expect(s.due()).toBe(false);
    expect(s.stopsAtEnd()).toBe(true);
    s.clear();
    expect(s.stopsAtEnd()).toBe(false);
  });
  it('picking again restarts the clock', () => {
    let t = 0;
    const s = new SleepTimer(() => t);
    s.set(30);
    t += 29 * 60_000;
    s.set(30);
    t += 2 * 60_000;
    expect(s.due()).toBe(false);
  });
  it('says "when it ends" for a film', () => {
    expect(sleepChoiceLabel('end', true)).toBe('When it ends');
    expect(sleepChoiceLabel('end')).toBe('After this episode');
    expect(sleepChoiceLabel(45)).toBe('45 minutes');
  });
});

describe('StillWatching', () => {
  it('asks after the chosen number of autoplays', () => {
    const w = new StillWatching(true, 3);
    for (let i = 0; i < 3; i++) {
      expect(w.shouldAsk()).toBe(false);
      w.autoplayStarted();
    }
    expect(w.shouldAsk()).toBe(true);
  });
  it('a press starts the count again', () => {
    const w = new StillWatching(true, 2);
    w.autoplayStarted();
    w.autoplayStarted();
    expect(w.shouldAsk()).toBe(true);
    w.interact();
    expect(w.shouldAsk()).toBe(false);
    expect(w.autoplayed).toBe(0);
  });
  it('off never asks', () => {
    const w = new StillWatching(false, 2);
    for (let i = 0; i < 20; i++) w.autoplayStarted();
    expect(w.shouldAsk()).toBe(false);
  });
  it('the number is one of the choices', () => {
    expect(STILL_CHOICES).toEqual([2, 3, 4, 5, 6, 8, 10, 12]);
    expect(validStillLimit(7)).toBe(STILL_DEFAULT);
    expect(validStillLimit(8)).toBe(8);
  });
});

describe('settings', () => {
  beforeEach(() => window.localStorage.clear());
  it('defaults to on and 3, and remembers a choice', () => {
    expect(loadStillSettings()).toEqual({ ask: true, limit: 3 });
    saveStillAsk(false);
    saveStillLimit(8);
    expect(loadStillSettings()).toEqual({ ask: false, limit: 8 });
    saveStillLimit(3);
    expect(loadStillSettings().limit).toBe(3);
  });
});

describe('looksLikeHostInteraction', () => {
  const prev = { positionMs: 10_000, paused: false, at: 1000 };
  it('plain playing is not an interaction', () => {
    expect(looksLikeHostInteraction(prev, { positionMs: 20_000, paused: false }, 11_000)).toBe(false);
  });
  it('a pause is', () => {
    expect(looksLikeHostInteraction(prev, { positionMs: 11_000, paused: true }, 2000)).toBe(true);
  });
  it('a seek is', () => {
    expect(looksLikeHostInteraction(prev, { positionMs: 70_000, paused: false }, 11_000)).toBe(true);
  });
  it('the first report is not', () => {
    expect(looksLikeHostInteraction(null, { positionMs: 0, paused: false }, 0)).toBe(false);
  });
});
