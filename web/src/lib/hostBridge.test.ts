import { afterEach, describe, expect, it, vi } from 'vitest';
import { envelope, hasHostPlayer, hostProfile, onHostEvent, parseHostEvent, sendToHost, WINDOWS_PROFILE, XBOX_PROFILE } from './hostBridge';

type W = { chrome?: unknown; __tachyonHost?: unknown };
afterEach(() => {
  delete (window as unknown as W).chrome;
  delete (window as unknown as W).__tachyonHost;
});

describe('hostBridge', () => {
  it('wraps commands in a versioned envelope', () => {
    expect(envelope({ type: 'seek', positionMs: 5 })).toEqual({ tachyon: 'v1', type: 'seek', positionMs: 5 });
    expect(envelope({ type: 'play', url: 'http://s/a.m3u8', hls: true, startMs: 0 })).toMatchObject({ tachyon: 'v1', type: 'play', hls: true });
  });

  it('parses host events and rejects foreign messages', () => {
    expect(parseHostEvent({ tachyon: 'v1', type: 'progress', positionMs: 1000, durationMs: 5000, paused: true })).toEqual({ type: 'progress', positionMs: 1000, durationMs: 5000, paused: true });
    expect(parseHostEvent(JSON.stringify({ tachyon: 'v1', type: 'closed', positionMs: 42 }))).toEqual({ type: 'closed', positionMs: 42 });
    expect(parseHostEvent({ tachyon: 'v1', type: 'ended' })).toEqual({ type: 'ended' });
    expect(parseHostEvent({ tachyon: 'v1', type: 'state', state: 'nope' })).toBeNull();
    expect(parseHostEvent({ tachyon: 'v2', type: 'ended' })).toBeNull();
    expect(parseHostEvent('not json')).toBeNull();
    expect(parseHostEvent(null)).toBeNull();
  });

  it('is absent in a plain browser', () => {
    expect(hasHostPlayer()).toBe(false);
    expect(hostProfile()).toBeNull();
    expect(sendToHost({ type: 'stop' })).toBe(false);
    expect(onHostEvent(() => undefined)()).toBeUndefined();
  });

  it('talks to a WebView2 host', () => {
    const listeners: ((e: { data: unknown }) => void)[] = [];
    const postMessage = vi.fn();
    (window as unknown as W).chrome = { webview: { postMessage, addEventListener: (_: string, l: (e: { data: unknown }) => void) => listeners.push(l), removeEventListener: vi.fn() } };
    expect(hasHostPlayer()).toBe(false); // webview without the host marker is not ours
    (window as unknown as W).__tachyonHost = { platform: 'xbox' };
    expect(hasHostPlayer()).toBe(true);
    expect(hostProfile()).toBe(XBOX_PROFILE);
    (window as unknown as W).__tachyonHost = { platform: 'windows' };
    expect(hostProfile()).toBe(WINDOWS_PROFILE);
    expect(WINDOWS_PROFILE.videoCodecs).not.toContain('hevc');
    (window as unknown as W).__tachyonHost = { platform: 'xbox' };
    expect(sendToHost({ type: 'pause' })).toBe(true);
    expect(postMessage).toHaveBeenCalledWith({ tachyon: 'v1', type: 'pause' });
    const got = vi.fn();
    onHostEvent(got);
    listeners[0]({ data: { tachyon: 'v1', type: 'ended' } });
    listeners[0]({ data: { other: 1 } });
    expect(got).toHaveBeenCalledTimes(1);
  });
});
