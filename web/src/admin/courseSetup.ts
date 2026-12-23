import type { AdminLibrary, LibraryInput, LibraryRule } from './types';

/** A folder the server thinks holds courses (GET /admin/libraries/suggestions). */
export interface LibrarySuggestion {
  kind: 'courses';
  name: string;
  source: string;
  pathPrefix: string;
  files: number;
  bytes: number;
  /** The library those files are filed in now (tried first when it also matches them). */
  currentLibrary: string | null;
  /** Ready to post as the new library's rules. */
  rules: LibraryRule[];
}

const norm = (p: string) => p.trim().replace(/\\/g, '/').replace(/^\/+|\/+$/g, '').toLowerCase();

/** Rules that could match files under `prefix` of `source` get it as an exclusion, so the new library wins them. */
export function excludeFolder(rules: LibraryRule[], source: string, prefix: string): LibraryRule[] {
  const want = norm(prefix);
  return rules.map((r) => {
    const applies = r.sources.length === 0 || r.sources.some((s) => s.toLowerCase() === source.toLowerCase());
    if (!applies || r.excludePrefixes.some((x) => norm(x) === want)) return r;
    return { ...r, excludePrefixes: [...r.excludePrefixes, prefix] };
  });
}

/** The two requests that make a suggestion real: the new library, and the old one without the folder. */
export function planSuggestion(s: LibrarySuggestion, libraries: AdminLibrary[]): { create: LibraryInput; update: { id: string; input: LibraryInput } | null } {
  const create: LibraryInput = { name: s.name, kind: 'courses', rules: s.rules };
  const old = s.currentLibrary ? libraries.find((l) => l.name === s.currentLibrary && l.kind !== 'courses') : undefined;
  if (!old) return { create, update: null };
  const rules = excludeFolder(old.rules, s.source, s.pathPrefix);
  if (rules.every((r, i) => r === old.rules[i])) return { create, update: null };
  return { create, update: { id: old.id, input: { name: old.name, kind: old.kind, rules } } };
}
