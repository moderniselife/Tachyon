import type { RequestHit } from '../api/requests';

/** TMDB matches the library doesn't already show: no duplicates, nothing the server found in the library or that has arrived. */
export function notInLibrary(hits: RequestHit[], libraryIds: string[]): RequestHit[] {
  const have = new Set(libraryIds);
  const seen = new Set<string>();
  const out: RequestHit[] = [];
  for (const h of hits) {
    const key = `${h.mediaType}-${h.tmdbId}`;
    if (seen.has(key)) continue;
    seen.add(key);
    if (h.status === 'available' || (h.titleId && (have.has(h.titleId) || h.status !== 'partial'))) continue;
    out.push(h);
  }
  return out;
}
