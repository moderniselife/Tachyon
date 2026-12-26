import { describe, expect, it } from 'vitest';
import type { PlaySession } from '../api/types';
import { StallCounter, ThroughputMeter, bufferAheadSeconds, buildSections, channelText, fmtRate, sectionsText, shortSession } from './playbackStats';

const session = {
  id: 'abcd-1234-efgh-5678',
  title: { title: 'A Film' },
  container: 'mkv',
  tracks: [
    { index: 1, type: 'video', codec: 'hevc', language: null, title: null, default: true },
    { index: 2, type: 'audio', codec: 'eac3', language: 'eng', title: null, default: true },
  ],
  video: { codec: 'hevc', width: 3840, height: 2160, bitrateKbps: 20000 },
  sourceLabel: 'Real Drive · indexed',
  fileId: 'f1',
  versions: [{ fileId: 'f1', label: '4K HDR10 · Remux', hdr: 'hdr10', audioChannels: 6, atmos: false }],
  method: 'transcode',
  hlsUrl: 'https://example.invalid/hls?token=secret',
  url: 'https://example.invalid/hls?token=secret',
  reasons: ['The video is HEVC and this browser cannot decode it'],
  subtitles: [],
} as unknown as PlaySession;

describe('ThroughputMeter', () => {
  it('averages bytes over the time spent downloading', () => {
    const m = new ThroughputMeter();
    m.add(1_000_000, 1000, 0);
    m.add(1_000_000, 1000, 1000);
    expect(m.bitsPerSecond(1000)).toBe(8_000_000);
  });
  it('forgets old pieces and ignores empty ones', () => {
    const m = new ThroughputMeter(5000);
    expect(m.bitsPerSecond(0)).toBeNull();
    m.add(0, 100, 0);
    m.add(500_000, 1000, 0);
    m.add(2_000_000, 1000, 9000);
    expect(m.bitsPerSecond(9000)).toBe(16_000_000);
  });
});

describe('buffer, stalls and labels', () => {
  it('counts only the range holding the playhead', () => {
    expect(bufferAheadSeconds([{ start: 0, end: 10 }, { start: 20, end: 60 }], 25)).toBe(35);
    expect(bufferAheadSeconds([{ start: 0, end: 10 }], 15)).toBe(0);
  });
  it('adds up stalls including one still going', () => {
    const c = new StallCounter();
    c.begin(1000);
    c.begin(1500);
    c.end(3000);
    c.begin(5000);
    expect(c.count).toBe(2);
    expect(c.totalAt(6000)).toBe(3000);
  });
  it('formats rates and channels', () => {
    expect(fmtRate(12_400_000)).toBe('12.4 Mbps');
    expect(fmtRate(850_000)).toBe('850 kbps');
    expect(fmtRate(null)).toBe('–');
    expect([channelText(2), channelText(6), channelText(8)]).toEqual(['stereo', '5.1', '7.1']);
    expect(shortSession('abcd-1234-efgh-5678')).toBe('abcd1234');
  });
});

describe('buildSections', () => {
  const live = { playerName: 'hls.js', bufferAhead: 12.34, stalls: 1, stalledMs: 2500, throughputBps: 30_000_000, levelBps: 8_000_000, droppedFrames: 3, totalFrames: 1000, fps: 23.976, lastError: null };
  const text = sectionsText(buildSections(session, null, null, live));
  it('shows what, how and how it is going', () => {
    expect(text).toContain('Video: HEVC · 4K 3840×2160');
    expect(text).toContain('HDR: HDR10');
    expect(text).toContain('Audio: EAC3 · ENG · 5.1');
    expect(text).toContain('Mode: Transcode');
    expect(text).toContain('Network speed: 30.0 Mbps');
    expect(text).toContain('Stream needs: 8.0 Mbps');
    expect(text).toContain('Buffer ahead: 12.3 s');
    expect(text).toContain('Stalls: 1 (2.5 s)');
    expect(text).toContain('Frame rate: 24.0 fps');
    expect(text).toContain('Last error: None');
  });
  it('never contains addresses or tokens', () => {
    expect(text).not.toMatch(/https?:|token|secret|abcd-1234/);
  });
});
