import type { ClientProfile } from '../api/types';
import { hostProfile } from './hostBridge';
import { readStore, SURROUND_KEY } from './storage';

/** The browser features the profile is built from (injectable for tests). */
export interface CapabilityEnv {
  canPlayType: (type: string) => string;
  /** MediaSource.isTypeSupported, when Media Source Extensions exist. */
  isTypeSupported?: (type: string) => boolean;
  /** Screen height in device pixels. */
  screenHeight?: number;
  hdrDisplay?: boolean;
  /** Estimated downlink in Mbit/s (Network Information API). */
  downlinkMbps?: number;
}

const VIDEO: [string, string][] = [
  ['h264', 'avc1.640028'],
  ['hevc', 'hvc1.1.6.L120.90'],
  ['av1', 'av01.0.08M.08'],
  ['vp9', 'vp09.00.40.08'],
];
const AUDIO: [string, string][] = [
  ['aac', 'mp4a.40.2'],
  ['ac3', 'ac-3'],
  ['eac3', 'ec-3'],
  ['opus', 'opus'],
  ['flac', 'flac'],
];

function maxHeightFor(px: number | undefined): number | undefined {
  if (!px) return undefined;
  for (const h of [720, 1080, 1440]) if (px <= h + 40) return h;
  return 2160;
}

/**
 * What this browser says it can play. Containers are what a `<video src>` can open directly;
 * codecs come from Media Source Extensions (falling back to `canPlayType`), which is also
 * what hls.js plays through, so the same answer holds for direct play and for HLS fMP4.
 */
export function buildProfile(env: CapabilityEnv): ClientProfile {
  const mse = (type: string): boolean => {
    if (env.isTypeSupported) return env.isTypeSupported(type);
    return env.canPlayType(type) !== '';
  };
  const containers: string[] = [];
  if (env.canPlayType('video/mp4') !== '') containers.push('mp4');
  if (env.canPlayType('video/webm') !== '') containers.push('webm');
  if (env.canPlayType('video/x-matroska') !== '') containers.push('mkv');
  const videoCodecs = VIDEO.filter(([, c]) => mse(`video/mp4; codecs="${c}"`) || (c.startsWith('vp09') && mse(`video/webm; codecs="${c}"`))).map(([n]) => n);
  const audioCodecs = AUDIO.filter(([, c]) => mse(`audio/mp4; codecs="${c}"`) || (c === 'opus' && mse(`audio/webm; codecs="${c}"`))).map(([n]) => n);
  if (env.canPlayType('audio/mpeg') !== '') audioCodecs.push('mp3');
  const nativeHls = env.canPlayType('application/vnd.apple.mpegurl') !== '';
  const hls = nativeHls || env.isTypeSupported !== undefined;
  const profile: ClientProfile = {
    containers,
    videoCodecs,
    audioCodecs,
    hdr: !!env.hdrDisplay && (videoCodecs.includes('hevc') || videoCodecs.includes('vp9') || videoCodecs.includes('av1')),
    subtitles: ['vtt'],
    hls,
  };
  // High 10: Chrome and Edge decode it in software, Safari and most TVs' browsers don't
  if (!mse('video/mp4; codecs="avc1.6E0028"')) profile.hardwareH264Only = true;
  const h = maxHeightFor(env.screenHeight);
  if (h) profile.maxHeight = h;
  if (env.downlinkMbps && env.downlinkMbps > 0) profile.maxBitrateKbps = Math.max(1500, Math.round(env.downlinkMbps * 1000 * 0.8));
  return profile;
}

/** The profile of the browser we're running in. */
export function detectProfile(): ClientProfile {
  const video = document.createElement('video');
  const mse = typeof window !== 'undefined' ? (window as unknown as { MediaSource?: { isTypeSupported(t: string): boolean } }).MediaSource : undefined;
  const conn = (navigator as unknown as { connection?: { downlink?: number } }).connection;
  return buildProfile({
    canPlayType: (t) => video.canPlayType(t),
    isTypeSupported: mse ? (t) => mse.isTypeSupported(t) : undefined,
    screenHeight: Math.round((window.screen?.height ?? 0) * (window.devicePixelRatio || 1)),
    hdrDisplay: typeof window.matchMedia === 'function' && window.matchMedia('(dynamic-range: high)').matches,
    downlinkMbps: conn?.downlink,
  });
}

/** The profile with the stereo request: the server mixes surround down (voices at full level) unless surround is kept. */
export function withSurround(profile: ClientProfile, keepSurround: boolean): ClientProfile {
  const { maxAudioChannels: _asked, ...rest } = profile;
  void _asked;
  return keepSurround ? rest : { ...rest, maxAudioChannels: 2 };
}

let cached: ClientProfile | null = null;
export function clientProfile(): ClientProfile {
  cached ??= hostProfile() ?? detectProfile();
  return withSurround(cached, readStore(SURROUND_KEY) === 'on');
}
