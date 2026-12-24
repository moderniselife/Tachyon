import type { DubMix, DubStatus } from '../api/dub';
import type { PlayTrack } from '../api/types';

/** The dub renditions a play session offers (audio tracks the server made). */
export const dubTracks = (tracks: PlayTrack[]): PlayTrack[] => tracks.filter((t) => t.type === 'audio' && t.generated === 'ai-dub');

/** Tracks a person picked between: the file's own audio, not the dub renditions. */
export const realAudioTracks = (tracks: PlayTrack[]): PlayTrack[] => tracks.filter((t) => t.type === 'audio' && t.generated !== 'ai-dub');

/** The language (tag) of the dub this session offers, if any. */
export function sessionDubLanguage(tracks: PlayTrack[]): string | null {
  return dubTracks(tracks)[0]?.language ?? null;
}

export const sameLanguage = (a: string | null | undefined, b: string | null | undefined) =>
  !!a && !!b && a.toLowerCase() === b.toLowerCase();

export interface RenditionLike {
  name?: string;
  url?: string;
  lang?: string;
}

/** Which mix an entry of the master playlist's audio group is: its address says (`dub/voice/...`), its name is the fallback. */
export function renditionKind(r: RenditionLike): 'original' | DubMix {
  const url = r.url ?? '';
  if (/\/dub\/voice\//.test(url)) return 'voice';
  if (/\/dub\/duck\//.test(url)) return 'duck';
  if (/\/dub\/original\//.test(url)) return 'original';
  const name = r.name ?? '';
  if (/\bdub\b.*(voice only|voices only)/i.test(name)) return 'voice';
  if (/\bdub\b/i.test(name)) return 'duck';
  return 'original';
}

/** The position in a player's audio list of the sound wanted, or -1 when it is not there (yet). */
export function renditionIndex(list: RenditionLike[], want: 'original' | DubMix, lang?: string | null): number {
  const hit = (strict: boolean) =>
    list.findIndex((r) => renditionKind(r) === want && (want === 'original' || !strict || !lang || !r.lang || sameLanguage(r.lang, lang)));
  const i = hit(true);
  return i >= 0 ? i : hit(false);
}

/**
 * The plain line under the player while a dub is on, or null when there is nothing to say.
 * `wasReady`: the dub had caught up before, so being behind again is "catching up", not a start.
 */
export function dubLine(st: Pick<DubStatus, 'state' | 'etaSecs'> | null | undefined, wasReady: boolean): string | null {
  if (!st) return null;
  switch (st.state) {
    case 'preparing': {
      if (wasReady) return 'Catching up. The original sound plays meanwhile.';
      const eta = st.etaSecs && st.etaSecs > 0 ? Math.max(1, Math.round(st.etaSecs)) : 0;
      if (eta >= 120) return `Dub starting, about ${Math.round(eta / 60)} min. The original sound plays meanwhile.`;
      return eta ? `Dub starting, about ${eta} s` : 'Dub starting';
    }
    case 'stopped':
      return 'Monthly AI limit reached. What is already dubbed still plays; the rest is the original sound.';
    case 'failed':
      return "The dub stopped because the voice service had a problem. You're hearing the original sound.";
    default:
      return null;
  }
}

/** A server error from starting a dub, in words a person can act on. */
export function dubStartError(status: number | undefined): string {
  switch (status) {
    case 403:
      return "Dubbing isn't available on this profile.";
    case 409:
      return "This stream can't carry a dub. Start it again to try once more.";
    case 503:
      return 'Dubbing is not set up on this server right now.';
    default:
      return "Couldn't start the dub. Try again in a moment.";
  }
}
