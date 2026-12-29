import { describe, expect, it } from 'vitest';
import { nudge, syncSubtitleTracks, timingLabel } from './subtitleTiming';

describe('subtitle timing', () => {
  it('reads plainly', () => {
    expect(timingLabel(0)).toBe('In sync');
    expect(timingLabel(250)).toBe('0.25 s later');
    expect(timingLabel(-1000)).toBe('1 s earlier');
    expect(timingLabel(1500)).toBe('1.5 s later');
  });
  it('moves within a minute, and 0 resets', () => {
    expect(nudge(0, 250)).toBe(250);
    expect(nudge(250, -500)).toBe(-250);
    expect(nudge(59_900, 250)).toBe(60_000);
    expect(nudge(1234, 0)).toBe(0);
  });
});

describe('which subtitle track shows', () => {
  // jsdom has no text tracks, so each <track> gets a stand-in `track` like the browser's.
  const video = (modes: Record<number, TextTrackMode>, extra: { mode: TextTrackMode }[] = []) => {
    const v = document.createElement('video');
    const all: { mode: TextTrackMode }[] = [];
    for (const [idx, mode] of Object.entries(modes)) {
      const el = document.createElement('track');
      el.dataset.sub = idx;
      const tt = { mode };
      Object.defineProperty(el, 'track', { value: tt });
      all.push(tt);
      v.appendChild(el);
    }
    Object.defineProperty(v, 'textTracks', { value: Object.assign([...all, ...extra], { addEventListener() {}, removeEventListener() {} }) });
    return { v, all };
  };
  it('shows only the chosen one, even when the browser switched another on', () => {
    const { v, all } = video({ 3: 'showing', 4: 'showing', 5: 'disabled' });
    syncSubtitleTracks(v, 5);
    expect(all.map((t) => t.mode)).toEqual(['disabled', 'disabled', 'showing']);
  });
  it('turns everything off when none is chosen, and tracks it does not own too', () => {
    const stray = { mode: 'showing' as TextTrackMode };
    const { v, all } = video({ 3: 'showing' }, [stray]);
    syncSubtitleTracks(v, null);
    expect(all[0].mode).toBe('disabled');
    expect(stray.mode).toBe('disabled');
  });
});
