import type { RequestHit } from '../api/requests';

/** What a typed text is compared against: lowercase, no accents, no punctuation, one space between words. */
export function fold(s: string): string {
  return s
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/&/g, ' and ')
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();
}

/** 0 exact title, 1 starts with the text, 2 contains it, 3 anything else (the server found it by other means). */
export function matchScore(query: string, title: string): number {
  const q = fold(query);
  const t = fold(title);
  if (!q) return 3;
  if (t === q) return 0;
  if (t.startsWith(q)) return 1;
  if (` ${t} `.includes(` ${q}`) || t.includes(q)) return 2;
  return 3;
}

/**
 * Orders items by how well their name matches the text. Equal scores keep the order they came in,
 * so the caller's order is the tie-break: put library items before requestable ones in `items`.
 */
export function rankByMatch<T>(items: T[], query: string, name: (t: T) => string): T[] {
  return items
    .map((item, i) => ({ item, i, s: matchScore(query, name(item)) }))
    .sort((a, b) => a.s - b.s || a.i - b.i)
    .map((x) => x.item);
}

export type Pill = 'play' | 'request' | 'requested';

/** The label on a requestable title: "Requested" once someone has asked for it. */
export function requestPill(status: string | null | undefined): Pill {
  return status === 'pending' || status === 'processing' || status === 'approved' || status === 'searching' || status === 'sent' ? 'requested' : 'request';
}

export type Mixed<L> = { type: 'library'; item: L } | { type: 'request'; hit: RequestHit };

/** Library titles and not-in-library titles in one list, best match first, library first on a tie. */
export function mixTitles<L extends { title: string }>(library: L[], requestable: RequestHit[], query: string): Mixed<L>[] {
  const all: Mixed<L>[] = [...library.map((item) => ({ type: 'library' as const, item })), ...requestable.map((hit) => ({ type: 'request' as const, hit }))];
  return rankByMatch(all, query, (m) => (m.type === 'library' ? m.item.title : m.hit.title));
}
