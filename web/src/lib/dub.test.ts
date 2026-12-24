import { describe, expect, it } from 'vitest';
import { dubLine, dubStartError, dubTracks, realAudioTracks, renditionIndex, renditionKind, sessionDubLanguage } from './dub';
import type { PlayTrack } from '../api/types';

const t = (index: number, extra: Partial<PlayTrack> = {}): PlayTrack => ({ index, type: 'audio', codec: 'aac', language: 'eng', title: null, default: false, ...extra });

describe('dub tracks', () => {
  const tracks = [t(1, { default: true }), t(5000, { language: 'ar-EG', generated: 'ai-dub', state: 'pending' }), t(5001, { language: 'ar-EG', generated: 'ai-dub' })];
  it('splits real audio from dubs', () => {
    expect(realAudioTracks(tracks).map((x) => x.index)).toEqual([1]);
    expect(dubTracks(tracks).map((x) => x.index)).toEqual([5000, 5001]);
    expect(sessionDubLanguage(tracks)).toBe('ar-EG');
    expect(sessionDubLanguage([t(1)])).toBeNull();
  });
});

describe('renditions', () => {
  const list = [
    { name: 'Original', url: '', lang: 'en' },
    { name: 'Arabic (Egyptian) (dub over original, ducked)', url: 'http://x/hls/s/dub/duck/index.m3u8', lang: 'ar-EG' },
    { name: 'Arabic (Egyptian) (dub, voice only)', url: 'http://x/hls/s/dub/voice/index.m3u8', lang: 'ar-EG' },
  ];
  it('tells the mixes apart by address, then by name', () => {
    expect(list.map(renditionKind)).toEqual(['original', 'duck', 'voice']);
    expect(renditionKind({ name: 'English (dub, voice only)' })).toBe('voice');
    expect(renditionKind({ name: 'English (dub)' })).toBe('duck');
  });
  it('finds the position to switch to', () => {
    expect(renditionIndex(list, 'original')).toBe(0);
    expect(renditionIndex(list, 'duck', 'ar-EG')).toBe(1);
    expect(renditionIndex(list, 'voice', 'ar-eg')).toBe(2);
    expect(renditionIndex([list[0]], 'voice')).toBe(-1);
  });
});

describe('dubLine', () => {
  it('says how the dub is doing in plain words', () => {
    expect(dubLine({ state: 'preparing', etaSecs: 20 }, false)).toBe('Dub starting, about 20 s');
    expect(dubLine({ state: 'preparing', etaSecs: null }, false)).toBe('Dub starting');
    expect(dubLine({ state: 'preparing', etaSecs: 200 }, false)).toContain('about 3 min');
    expect(dubLine({ state: 'preparing', etaSecs: 5 }, true)).toContain('Catching up');
    expect(dubLine({ state: 'stopped', etaSecs: null }, true)).toContain('Monthly AI limit reached');
    expect(dubLine({ state: 'failed', etaSecs: null }, false)).toContain('original sound');
    expect(dubLine({ state: 'ready', etaSecs: 0 }, true)).toBeNull();
    expect(dubLine(undefined, false)).toBeNull();
  });
  it('words start errors', () => {
    expect(dubStartError(403)).toContain("isn't available");
    expect(dubStartError(500)).toContain('Try again');
  });
});
