import { describe, expect, it } from 'vitest';
import { buildProfile, keepSurround, outputTakesSurround, surroundChoice, surroundNote, withSurround, type CapabilityEnv } from './capabilities';

const supports = (list: string[]) => (t: string) => list.some((x) => t.includes(x));

function env(over: Partial<CapabilityEnv> & { types?: string[]; plays?: string[] }): CapabilityEnv {
  return {
    canPlayType: (t) => (supports(over.plays ?? ['video/mp4', 'video/webm', 'audio/mpeg'])(t) ? 'probably' : ''),
    isTypeSupported: over.isTypeSupported ?? supports(over.types ?? []),
    screenHeight: over.screenHeight,
    hdrDisplay: over.hdrDisplay,
    downlinkMbps: over.downlinkMbps,
  };
}

describe('buildProfile', () => {
  it('describes a Chrome-like browser: no MKV, H.264/VP9/AV1, AAC/Opus/FLAC', () => {
    const p = buildProfile(env({ types: ['avc1', 'vp09', 'av01', 'mp4a.40.2', 'opus', 'flac'], screenHeight: 1080 }));
    expect(p.containers).toEqual(['mp4', 'webm']);
    expect(p.videoCodecs).toEqual(['h264', 'av1', 'vp9']);
    expect(p.audioCodecs).toEqual(['aac', 'opus', 'flac', 'mp3']);
    expect(p.hls).toBe(true);
    expect(p.hdr).toBe(false);
    expect(p.maxHeight).toBe(1080);
    expect(p.subtitles).toEqual(['vtt']);
  });

  it('describes Safari: HEVC and Dolby audio through MSE, native HLS, HDR display', () => {
    const p = buildProfile(
      env({ plays: ['video/mp4', 'audio/mpeg', 'application/vnd.apple.mpegurl'], types: ['avc1', 'hvc1', 'mp4a.40.2', 'ac-3', 'ec-3'], hdrDisplay: true, screenHeight: 2160 }),
    );
    expect(p.containers).toEqual(['mp4']);
    expect(p.videoCodecs).toEqual(['h264', 'hevc']);
    expect(p.audioCodecs).toEqual(['aac', 'ac3', 'eac3', 'mp3']);
    expect(p.hdr).toBe(true);
    expect(p.maxHeight).toBe(2160);
  });

  it('lists MKV only when the browser claims to play it', () => {
    const p = buildProfile(env({ plays: ['video/mp4', 'video/x-matroska'], types: ['avc1'] }));
    expect(p.containers).toEqual(['mp4', 'mkv']);
  });

  it('iOS-style: no MSE, canPlayType and native HLS', () => {
    const p = buildProfile({
      canPlayType: (t) => (['video/mp4', 'application/vnd.apple.mpegurl', 'audio/mp4'].some((x) => t.includes(x)) ? 'maybe' : ''),
    });
    expect(p.hls).toBe(true);
    expect(p.videoCodecs).toContain('h264');
    expect(p.maxHeight).toBeUndefined();
  });

  it('asks for 10-bit H.264 to be converted only where the browser cannot decode it', () => {
    expect(buildProfile(env({ types: ['avc1'] })).hardwareH264Only).toBeUndefined();
    expect(buildProfile(env({ types: ['avc1.64'] })).hardwareH264Only).toBe(true);
  });

  it('no MSE and no native HLS means no HLS', () => {
    const p = buildProfile({ canPlayType: (t) => (t === 'video/mp4' ? 'probably' : '') });
    expect(p.hls).toBe(false);
  });

  it('HDR needs a capable codec as well as a display', () => {
    expect(buildProfile(env({ types: ['avc1'], hdrDisplay: true })).hdr).toBe(false);
  });

  it('sets no bitrate limit from the browser\'s downlink figure (Chrome never reports more than 10 Mbit/s)', () => {
    expect(buildProfile(env({ types: ['avc1'], downlinkMbps: 10 })).maxBitrateKbps).toBeUndefined();
    expect(buildProfile(env({ types: ['avc1'], downlinkMbps: 0.5 })).maxBitrateKbps).toBeUndefined();
    expect(buildProfile(env({ types: ['avc1'] })).maxBitrateKbps).toBeUndefined();
  });

  it('buckets screen heights', () => {
    expect(buildProfile(env({ screenHeight: 800 })).maxHeight).toBe(1080);
    expect(buildProfile(env({ screenHeight: 600 })).maxHeight).toBe(720);
    expect(buildProfile(env({ screenHeight: 1440 })).maxHeight).toBe(1440);
    expect(buildProfile(env({ screenHeight: 3000 })).maxHeight).toBe(2160);
  });

  it('asks for stereo unless surround sound is kept', () => {
    const p = buildProfile(env({ plays: ['video/mp4'], types: ['avc1', 'mp4a.40.2', 'ac-3'] }));
    expect(p.maxAudioChannels).toBeUndefined();
    expect(withSurround(p, false).maxAudioChannels).toBe(2);
    expect(withSurround(p, true).maxAudioChannels).toBeUndefined();
    expect(withSurround(withSurround(p, false), true)).toEqual(p);
    expect(withSurround(p, false).audioCodecs).toEqual(p.audioCodecs);
  });

  it('decides surround by the choice, and for Automatic by the output channels', () => {
    expect(surroundChoice(null)).toBe('auto');
    expect(surroundChoice('on')).toBe('on');
    expect(surroundChoice('off')).toBe('off');
    expect(surroundChoice('junk')).toBe('auto');
    expect(outputTakesSurround(8)).toBe(true);
    expect(outputTakesSurround(6)).toBe(true);
    expect(outputTakesSurround(2)).toBe(false);
    expect(outputTakesSurround(undefined)).toBe(false);
    expect(keepSurround('auto', 8)).toBe(true);
    expect(keepSurround('auto', 2)).toBe(false);
    expect(keepSurround('auto', undefined)).toBe(false);
    expect(keepSurround('on', 2)).toBe(true);
    expect(keepSurround('off', 8)).toBe(false);
    expect(surroundNote('auto', 8)).toMatch(/^Automatic \(surround\)/);
    expect(surroundNote('auto', 2)).toMatch(/^Automatic \(stereo\)/);
  });
});
