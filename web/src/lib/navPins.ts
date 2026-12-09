// Navigation pinning and fitting: which destinations get their own slot in the top bar, and how
// many of them fit. Everything else lives in the Libraries menu, so the bar stays short however
// many libraries there are.
import type { Library, LibraryKind } from '../api/types';
import { readJson, writeJson } from './storage';

export const LIVE_PIN = 'live';
export const pinKey = (profileId: string | null) => `tachyon.navpins.${profileId ?? 'default'}`;

export type LibraryGroupId = 'movies' | 'shows' | 'anime' | 'music' | 'other';
export const GROUP_LABELS: Record<LibraryGroupId, string> = { movies: 'Movies', shows: 'Shows', anime: 'Anime', music: 'Music', other: 'Other' };
const GROUP_ORDER: LibraryGroupId[] = ['movies', 'shows', 'anime', 'music', 'other'];
const DEFAULT_KINDS: LibraryKind[] = ['movies', 'shows', 'anime', 'music'];

export const groupOf = (kind: LibraryKind): LibraryGroupId => (kind === 'movies' || kind === 'shows' || kind === 'anime' || kind === 'music' ? kind : 'other');

/** Libraries grouped by type, keeping the admin's order inside each group; empty groups are dropped. */
export function groupLibraries(libraries: Library[]): { id: LibraryGroupId; label: string; libraries: Library[] }[] {
  return GROUP_ORDER.map((id) => ({ id, label: GROUP_LABELS[id], libraries: libraries.filter((l) => groupOf(l.kind) === id) })).filter((g) => g.libraries.length > 0);
}

/** The first library of each kind (in library order), then Live TV when it is on. */
export function defaultPins(libraries: Library[], liveEnabled: boolean): string[] {
  const out: string[] = [];
  for (const l of libraries) {
    if (DEFAULT_KINDS.includes(l.kind) && !out.some((id) => libraries.find((x) => x.id === id)?.kind === l.kind)) out.push(l.id);
  }
  if (liveEnabled) out.push(LIVE_PIN);
  return out;
}

/** Saved pins win over the defaults; ids of libraries that no longer exist are dropped. */
export function resolvePins(stored: string[] | null, libraries: Library[], liveEnabled: boolean): string[] {
  if (!stored) return defaultPins(libraries, liveEnabled);
  const known = new Set(libraries.map((l) => l.id));
  return stored.filter((id, i) => stored.indexOf(id) === i && ((id === LIVE_PIN && liveEnabled) || known.has(id)));
}

export const togglePin = (pins: string[], id: string): string[] => (pins.includes(id) ? pins.filter((p) => p !== id) : [...pins, id]);

export function loadPins(profileId: string | null): string[] | null {
  const v = readJson<unknown>(pinKey(profileId), null);
  return Array.isArray(v) && v.every((x) => typeof x === 'string') ? (v as string[]) : null;
}
export const savePins = (profileId: string | null, pins: string[]) => writeJson(pinKey(profileId), pins);

/** How many of the leading items fit in `available` px (each preceded by `gap`). Never negative. */
export function fitCount(widths: number[], available: number, gap = 0): number {
  let used = 0;
  let n = 0;
  for (const w of widths) {
    used += w + gap;
    if (used > available) break;
    n++;
  }
  return n;
}
