import type { CollectionRules } from './types';

/** Comma- or newline-separated text to a trimmed list without blanks or repeats. */
export function parseList(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of text.split(/[,\n]/)) {
    const v = part.trim();
    if (v && !seen.has(v.toLowerCase())) {
      seen.add(v.toLowerCase());
      out.push(v);
    }
  }
  return out;
}

const num = (s: string): number | undefined => {
  const n = Number(s);
  return s.trim() !== '' && Number.isFinite(n) ? n : undefined;
};

/** The text fields of the editor. */
export interface RuleForm {
  library: string;
  kind: string;
  genres: string;
  yearMin: string;
  yearMax: string;
  ratingMin: string;
  ratingMax: string;
  addedWithinDays: string;
  networks: string;
  keywords: string;
  status: string;
  watched: string;
  titleRegex: string;
  tmdbCollection: string;
  sort: string;
  limit: string;
}

export const blankForm: RuleForm = { library: '', kind: '', genres: '', yearMin: '', yearMax: '', ratingMin: '', ratingMax: '', addedWithinDays: '', networks: '', keywords: '', status: '', watched: '', titleRegex: '', tmdbCollection: '', sort: '', limit: '' };

/** Rules the server understands, leaving out every field left blank. */
export function rulesFromForm(f: RuleForm): CollectionRules {
  const r: CollectionRules = {};
  const library = num(f.library);
  if (library !== undefined) r.library = library;
  if (f.kind === 'movie' || f.kind === 'show') r.kind = f.kind;
  for (const k of ['genres', 'networks', 'keywords', 'status'] as const) {
    const l = parseList(f[k]);
    if (l.length) r[k] = l;
  }
  for (const k of ['yearMin', 'yearMax', 'ratingMin', 'ratingMax', 'addedWithinDays', 'limit'] as const) {
    const n = num(f[k]);
    if (n !== undefined) r[k] = n;
  }
  if (f.watched === 'watched' || f.watched === 'unwatched' || f.watched === 'in-progress') r.watched = f.watched;
  if (f.titleRegex.trim()) r.titleRegex = f.titleRegex.trim();
  if (f.tmdbCollection.trim()) r.tmdbCollection = f.tmdbCollection.trim();
  if (f.sort) r.sort = f.sort;
  return r;
}

export function formFromRules(r: CollectionRules | undefined): RuleForm {
  const x = r ?? {};
  const s = (v: unknown) => (v === undefined || v === null ? '' : String(v));
  return {
    library: s(x.library), kind: s(x.kind), genres: (x.genres ?? []).join(', '), yearMin: s(x.yearMin), yearMax: s(x.yearMax),
    ratingMin: s(x.ratingMin), ratingMax: s(x.ratingMax), addedWithinDays: s(x.addedWithinDays), networks: (x.networks ?? []).join(', '),
    keywords: (x.keywords ?? []).join(', '), status: (x.status ?? []).join(', '), watched: s(x.watched), titleRegex: s(x.titleRegex),
    tmdbCollection: s(x.tmdbCollection), sort: s(x.sort), limit: s(x.limit),
  };
}

/** The ids with `id` moved one place up (-1) or down (1). */
export function shift(ids: string[], id: string, by: -1 | 1): string[] {
  const i = ids.indexOf(id);
  const j = i + by;
  if (i < 0 || j < 0 || j >= ids.length) return ids;
  const next = ids.slice();
  [next[i], next[j]] = [next[j], next[i]];
  return next;
}
