import { describe, expect, it } from 'vitest';
import type { PlaySession } from '../api/types';
import { activeAudio, isBurnIn, modeLabel, usesHls } from './playback';
import { mockDecision } from '../mock/data';

const tracks = [
  { index: 0, type: 'video' as const, codec: 'hevc', language: null, title: null, default: true },
  { index: 1, type: 'audio' as const, codec: 'ac3', language: 'eng', title: null, default: true },
  { index: 2, type: 'audio' as const, codec: 'aac', language: 'jpn', title: null, default: false },
  { index: 3, type: 'subtitle' as const, codec: 'subrip', language: 'eng', title: null, default: false },
  { index: 4, type: 'subtitle' as const, codec: 'pgs', language: 'eng', title: null, default: false },
];
const sub = { index: 3, language: 'eng', title: null, codec: 'subrip', url: '/x.vtt', external: false, forced: false, default: false };

describe('playback helpers', () => {
  it('labels the mode', () => {
    expect(modeLabel({ method: 'direct', container: 'mkv' })).toBe('Direct play · MKV');
    expect(modeLabel({ method: 'direct', container: 'other' })).toBe('Direct play');
    expect(modeLabel({ method: 'remux', container: 'other' })).toBe('Direct stream');
    expect(modeLabel({ method: 'transcode', container: 'other' })).toBe('Transcode');
    // an older server sends no method
    expect(modeLabel({ method: undefined as unknown as 'direct', container: 'mp4' })).toBe('Direct play · MP4');
  });

  it('knows which subtitles have to be burned in', () => {
    expect(isBurnIn({ subtitles: [sub] }, tracks[3])).toBe(false);
    expect(isBurnIn({ subtitles: [sub] }, tracks[4])).toBe(true);
    expect(isBurnIn({ subtitles: [sub] }, tracks[1])).toBe(false);
  });

  it('uses HLS only when there is a playlist for a non-direct method', () => {
    expect(usesHls({ method: 'direct', hlsUrl: null })).toBe(false);
    expect(usesHls({ method: 'remux', hlsUrl: '/api/v1/hls/a/master.m3u8' })).toBe(true);
    expect(usesHls({ method: 'transcode', hlsUrl: null })).toBe(false);
  });

  it('picks the audio track playing', () => {
    const s = { tracks } as Pick<PlaySession, 'tracks'>;
    expect(activeAudio(s, null)?.index).toBe(1);
    expect(activeAudio(s, 2)?.index).toBe(2);
    expect(activeAudio(s, 99)?.index).toBe(1);
  });
});

describe('mock decisions', () => {
  const browser = { containers: ['mp4'], videoCodecs: ['h264'], audioCodecs: ['aac'], hdr: false, subtitles: ['vtt'], hls: true };
  it('follows the same rules as the server', () => {
    expect(mockDecision(undefined).method).toBe('direct');
    expect(mockDecision(browser).method).toBe('transcode');
    expect(mockDecision(browser).reasons[0]).toContain('hevc');
    const mkvOk = { ...browser, containers: ['mp4', 'mkv'], videoCodecs: ['h264', 'hevc'] };
    expect(mockDecision(mkvOk).method).toBe('direct');
    expect(mockDecision({ ...mkvOk, containers: ['mp4'] }).method).toBe('remux');
    expect(mockDecision(mkvOk, 2).reasons).toEqual(['audio track 2 selected']);
    expect(mockDecision(mkvOk, undefined, 6).method).toBe('transcode');
  });
});
