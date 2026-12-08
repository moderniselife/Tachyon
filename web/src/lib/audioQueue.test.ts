import { describe, expect, it } from 'vitest';
import {
  audioCodecsFor, cycleRepeat, emptyQueue, enqueueLast, enqueueNext, gaplessPaddingSec, gaplessStartSec, moveItem, nextIndex, prevAction, prevIndex,
  preloadIndex, removeAt, replayGainVolume, shouldSwitch, shuffleUpcoming, switchLeadSec, type QueueLike, type QueueState,
} from './audioQueue';

const item = (id: string, extra: Partial<QueueLike> = {}): QueueLike => ({ id, ...extra });
const q = (ids: string[], index: number, repeat: QueueState['repeat'] = 'off'): QueueState => ({ items: ids.map((i) => item(i)), index, repeat });
const ids = (s: QueueState) => s.items.map((i) => i.id).join('');

describe('next / previous', () => {
  it('advances and stops at the end', () => {
    expect(nextIndex(3, 0, 'off')).toBe(1);
    expect(nextIndex(3, 2, 'off')).toBeNull();
    expect(nextIndex(0, 0, 'off')).toBeNull();
  });
  it('repeat all wraps, repeat one stays unless skipped by hand', () => {
    expect(nextIndex(3, 2, 'all')).toBe(0);
    expect(nextIndex(3, 1, 'one')).toBe(1);
    expect(nextIndex(3, 1, 'one', true)).toBe(2);
    expect(nextIndex(3, 2, 'one', true)).toBe(0); // skipping under repeat-one behaves like repeat-all
  });
  it('previous wraps only with repeat all', () => {
    expect(prevIndex(3, 1, 'off')).toBe(0);
    expect(prevIndex(3, 0, 'off')).toBeNull();
    expect(prevIndex(3, 0, 'all')).toBe(2);
  });
  it('back restarts the track after a few seconds', () => {
    expect(prevAction(10, 3, 2, 'off')).toEqual({ restart: true });
    expect(prevAction(1, 3, 2, 'off')).toEqual({ to: 1 });
    expect(prevAction(1, 3, 0, 'off')).toEqual({ restart: true });
  });
  it('preloads the next track, but not for repeat-one or the last track', () => {
    expect(preloadIndex(3, 0, 'off')).toBe(1);
    expect(preloadIndex(3, 2, 'off')).toBeNull();
    expect(preloadIndex(3, 2, 'all')).toBe(0);
    expect(preloadIndex(3, 1, 'one')).toBeNull();
    expect(preloadIndex(1, 0, 'all')).toBeNull();
  });
});

describe('editing', () => {
  it('removing keeps the playing track playing', () => {
    expect(removeAt(q(['a', 'b', 'c', 'd'], 2), 0)).toMatchObject({ index: 1 });
    expect(ids(removeAt(q(['a', 'b', 'c', 'd'], 2), 0))).toBe('bcd');
    expect(removeAt(q(['a', 'b', 'c', 'd'], 1), 3).index).toBe(1);
  });
  it('removing the playing track moves on to what takes its place, clamped to the end', () => {
    expect(removeAt(q(['a', 'b', 'c'], 1), 1).index).toBe(1);
    expect(removeAt(q(['a', 'b', 'c'], 2), 2).index).toBe(1);
    expect(removeAt(q(['a'], 0), 0)).toMatchObject({ items: [], index: -1 });
  });
  it('moves items without losing the playing one', () => {
    const m = moveItem(q(['a', 'b', 'c', 'd'], 1), 0, 2);
    expect(ids(m)).toBe('bcad');
    expect(m.items[m.index].id).toBe('b');
    const n = moveItem(q(['a', 'b', 'c', 'd'], 1), 3, 0);
    expect(ids(n)).toBe('dabc');
    expect(n.items[n.index].id).toBe('b');
    const p = moveItem(q(['a', 'b', 'c', 'd'], 1), 1, 3);
    expect(p.items[p.index].id).toBe('b');
    expect(moveItem(q(['a', 'b'], 0), 0, 5)).toEqual(q(['a', 'b'], 0));
  });
  it('plays next / queues last', () => {
    expect(ids(enqueueNext(q(['a', 'b', 'c'], 0), [item('x'), item('y')]))).toBe('axybc');
    expect(ids(enqueueLast(q(['a', 'b'], 0), [item('x')]))).toBe('abx');
    expect(enqueueLast(emptyQueue(), [item('x')]).index).toBe(0);
    expect(enqueueNext(emptyQueue(), [item('x')])).toMatchObject({ index: 0 });
  });
  it('shuffles only what is still to come', () => {
    let n = 0;
    const rng = () => [0.1, 0.9, 0.4, 0.7][n++ % 4];
    const s = shuffleUpcoming(q(['a', 'b', 'c', 'd', 'e'], 1), rng);
    expect(ids(s).slice(0, 2)).toBe('ab');
    expect(ids(s).slice(2).split('').sort().join('')).toBe('cde');
    expect(shuffleUpcoming(q(['a'], 0)).items).toHaveLength(1);
  });
  it('cycles repeat modes', () => {
    expect([cycleRepeat('off'), cycleRepeat('all'), cycleRepeat('one')]).toEqual(['all', 'one', 'off']);
  });
});

describe('gapless timing', () => {
  const lame = { encoderDelay: 1105, encoderPadding: 1152, sampleRate: 44100 };
  it('converts samples to seconds', () => {
    expect(gaplessStartSec({ id: 'a', gapless: lame })).toBeCloseTo(0.02506, 4);
    expect(gaplessPaddingSec({ id: 'a', gapless: lame })).toBeCloseTo(0.02612, 4);
    expect(gaplessStartSec({ id: 'a' })).toBe(0);
    expect(gaplessStartSec({ id: 'a', gapless: { encoderDelay: 5, encoderPadding: null, sampleRate: null } })).toBe(0);
  });
  it('switches early only for tracks that flow into the next', () => {
    const a = { id: 'a', continuesToNext: true, gapless: lame };
    const b = { id: 'b', gapless: lame };
    const lead = switchLeadSec(a, b)!;
    expect(lead).toBeCloseTo(0.02612 + 0.02506 + 0.06, 4);
    expect(switchLeadSec({ id: 'a', continuesToNext: false }, b)).toBeNull();
    expect(switchLeadSec(a, undefined)).toBeNull();
    expect(shouldSwitch(a, b, 100, 200)).toBe(false);
    expect(shouldSwitch(a, b, 199.9, 200)).toBe(true);
    expect(shouldSwitch(a, b, 199.9, NaN)).toBe(false);
    expect(shouldSwitch({ id: 'a' }, b, 199.99, 200)).toBe(false);
  });
});

describe('replay gain and codecs', () => {
  it('attenuates but never amplifies', () => {
    expect(replayGainVolume(-6)).toBeCloseTo(0.501, 2);
    expect(replayGainVolume(+3)).toBe(1);
    expect(replayGainVolume(null)).toBe(1);
    expect(replayGainVolume(-3, -10, true)).toBeCloseTo(0.316, 2);
    expect(replayGainVolume(null, -6)).toBeCloseTo(0.501, 2);
  });
  it('lists what the browser can play', () => {
    const can = (t: string) => (t.includes('flac') || t === 'audio/mpeg' ? 'probably' : '');
    expect(audioCodecsFor(can)).toEqual(['mp3', 'flac']);
  });
});
