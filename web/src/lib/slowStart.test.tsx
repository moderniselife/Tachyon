import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SLOW_START_FIRST, SLOW_START_SECOND, heavyKind, sessionHeavy, slowStartMessage, type HeavyKind } from './slowStart';
import { SlowStartNotice } from '../player/SlowStartNotice';
import type { PlaySession } from '../api/types';

describe('slowStartMessage', () => {
  it('says nothing before 5 seconds', () => {
    expect(slowStartMessage(0)).toBeNull();
    expect(slowStartMessage(4_999, '4k-hdr')).toBeNull();
  });
  it('gives the first notice from 5 seconds', () => {
    expect(slowStartMessage(5_000)).toBe(SLOW_START_FIRST);
    expect(slowStartMessage(19_999)).toBe(SLOW_START_FIRST);
  });
  it('says up front that a 4K HDR file takes longer', () => {
    expect(slowStartMessage(5_000, '4k-hdr')).toMatch(/^This is a 4K HDR file, so it can take longer to start\./);
    expect(slowStartMessage(5_000, '4k')).toMatch(/4K file/);
    expect(slowStartMessage(5_000, 'hdr')).toMatch(/HDR file/);
  });
  it('gives the stronger notice from 20 seconds', () => {
    expect(slowStartMessage(20_000)).toBe(SLOW_START_SECOND);
    expect(slowStartMessage(60_000, '4k')).toBe(SLOW_START_SECOND);
  });
});

describe('heavyKind', () => {
  it('reads 4K and HDR', () => {
    expect(heavyKind({ height: 2160, hdr: 'HDR10' })).toBe('4k-hdr');
    expect(heavyKind({ height: 2160, hdr: null })).toBe('4k');
    expect(heavyKind({ height: 1080, hdr: 'Dolby Vision' })).toBe('hdr');
    expect(heavyKind({ height: 1080, hdr: 'SDR' })).toBeNull();
    expect(heavyKind(null)).toBeNull();
  });
  it('uses the version being played', () => {
    const s = { fileId: 'b', video: { codec: 'hevc', width: 3840, height: 2160, bitrateKbps: null },
      versions: [{ fileId: 'a', hdr: null, resolution: 1080 }, { fileId: 'b', hdr: 'HDR10', resolution: 2160 }] } as unknown as PlaySession;
    expect(sessionHeavy(s)).toBe('4k-hdr');
  });
});

describe('SlowStartNotice', () => {
  let root: Root | null = null;
  let host: HTMLDivElement | null = null;
  beforeEach(() => { vi.useFakeTimers(); host = document.createElement('div'); document.body.append(host); root = createRoot(host); });
  afterEach(() => { act(() => root!.unmount()); host?.remove(); vi.useRealTimers(); });
  const show = (starting: boolean, heavy: HeavyKind = null) => act(() => root!.render(<SlowStartNotice starting={starting} heavy={heavy} />));
  const text = () => host!.textContent;

  it('appears at 5 s, gets stronger at 20 s and goes when playback starts', () => {
    show(true);
    expect(text()).toBe('');
    act(() => { vi.advanceTimersByTime(5_000); });
    expect(text()).toBe(SLOW_START_FIRST);
    act(() => { vi.advanceTimersByTime(15_000); });
    expect(text()).toBe(SLOW_START_SECOND);
    show(false);
    expect(text()).toBe('');
  });

  it('says 4K HDR up front', () => {
    show(true, '4k-hdr');
    act(() => { vi.advanceTimersByTime(5_000); });
    expect(text()).toContain('4K HDR file');
  });

  it('never shows for a quick start', () => {
    show(true);
    act(() => { vi.advanceTimersByTime(3_000); });
    show(false);
    act(() => { vi.advanceTimersByTime(30_000); });
    expect(text()).toBe('');
  });

  it('counts again for a new start', () => {
    show(true);
    act(() => { vi.advanceTimersByTime(6_000); });
    show(false);
    show(true);
    expect(text()).toBe('');
    act(() => { vi.advanceTimersByTime(5_000); });
    expect(text()).toBe(SLOW_START_FIRST);
  });
});
