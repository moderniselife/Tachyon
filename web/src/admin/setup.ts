// Pure helpers for the first-run wizard (no React), so they can be tested on their own.
import type { LibraryInput, LibraryKind, SourceInput } from './types';

export const STEPS = ['account', 'source', 'libraries', 'metadata', 'done'] as const;
export type Step = (typeof STEPS)[number];

export const STEP_LABELS: Record<Step, string> = {
  account: 'Admin account',
  source: 'Add a source',
  libraries: 'Libraries',
  metadata: 'Metadata',
  done: 'Done',
};

export function nextStep(s: Step): Step {
  return STEPS[Math.min(STEPS.indexOf(s) + 1, STEPS.length - 1)];
}

export function prevStep(s: Step): Step {
  return STEPS[Math.max(STEPS.indexOf(s) - 1, 0)];
}

export interface SourceDraft {
  name: string;
  kind: 'local' | 'http';
  root: string;
  baseUrl: string;
  user: string;
  password: string;
}

export const emptySource = (): SourceDraft => ({ name: '', kind: 'local', root: '', baseUrl: '', user: '', password: '' });

/** Lowercase letters, digits, `-` and `_`, as the server requires of a source name. */
export function slugName(s: string): string {
  return s
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^[-_]+|[-_]+$/g, '')
    .slice(0, 40);
}

/** A name to offer: the folder's name, or the server's host name. */
export function suggestName(d: Pick<SourceDraft, 'kind' | 'root' | 'baseUrl'>): string {
  if (d.kind === 'local') {
    const last = d.root.trim().replace(/\/+$/, '').split('/').pop() ?? '';
    return slugName(last);
  }
  try {
    return slugName(new URL(d.baseUrl.trim()).hostname.split('.').slice(0, 2).join('-'));
  } catch {
    return '';
  }
}

export type SourceErrors = Partial<Record<'name' | 'root' | 'baseUrl', string>>;

/** What is wrong with a source before the server is asked. `needName` is off for a plain connection test. */
export function validateSource(d: SourceDraft, existing: string[], needName = true): SourceErrors {
  const e: SourceErrors = {};
  if (needName) {
    const n = d.name.trim();
    if (!n) e.name = 'Give it a short name.';
    else if (slugName(n) !== n) e.name = 'Use lowercase letters, digits, - and _ only.';
    else if (existing.includes(n)) e.name = 'A source with that name already exists.';
  }
  if (d.kind === 'local') {
    if (!d.root.trim().startsWith('/')) e.root = 'Give the full path of the folder, starting with /, for example /mnt/media.';
  } else if (!/^https?:\/\/\S+$/i.test(d.baseUrl.trim())) {
    e.baseUrl = 'Start with http:// or https://.';
  }
  return e;
}

/** The request body for the API: empty optional fields are left out. */
export function sourceBody(d: SourceDraft): SourceInput {
  if (d.kind === 'local') return { name: d.name.trim(), kind: 'local', root: d.root.trim() };
  const b: SourceInput = { name: d.name.trim(), kind: 'http', baseUrl: d.baseUrl.trim() };
  if (d.user.trim()) b.user = d.user.trim();
  if (d.password) b.password = d.password;
  return b;
}

export interface LibraryPreset {
  kind: LibraryKind;
  label: string;
  name: string;
  hint: string;
}

export const LIBRARY_PRESETS: LibraryPreset[] = [
  { kind: 'movies', label: 'Movies', name: 'Movies', hint: 'Films, one folder or file each' },
  { kind: 'shows', label: 'TV shows', name: 'Shows', hint: 'Series with seasons and episodes' },
  { kind: 'anime', label: 'Anime', name: 'Anime', hint: 'Absolute-numbered and seasonal anime' },
  { kind: 'music', label: 'Music', name: 'Music', hint: 'Albums and artists, read from tags' },
  { kind: 'photos', label: 'Photos', name: 'Photos', hint: 'Pictures and short clips' },
  { kind: 'books', label: 'Books', name: 'Books', hint: 'E-books and audiobooks' },
  { kind: 'courses', label: 'Courses', name: 'Courses', hint: 'Video courses: sections and lessons, with progress' },
];

export interface LibraryDraft {
  kind: LibraryKind;
  enabled: boolean;
  name: string;
  source: string;
  /** Folder inside the source (`Movies`, `/TV/`); empty = everything in the source. */
  prefix: string;
}

export function emptyLibraries(source = ''): LibraryDraft[] {
  return LIBRARY_PRESETS.map((p) => ({ kind: p.kind, enabled: false, name: p.name, source, prefix: '' }));
}

const cleanPrefix = (p: string) => p.trim().replace(/\\/g, '/').replace(/^\/+/, '').replace(/\/+$/, '');

/** One request body per ticked library. */
export function libraryBodies(drafts: LibraryDraft[]): LibraryInput[] {
  return drafts
    .filter((d) => d.enabled)
    .map((d) => {
      const prefix = cleanPrefix(d.prefix);
      return {
        name: d.name.trim(),
        kind: d.kind,
        rules: [{ sources: d.source ? [d.source] : [], pathPrefixes: prefix ? [prefix] : [], excludePrefixes: [], all: !d.source && !prefix }],
      };
    });
}

export interface LibraryProblem {
  kind: LibraryKind;
  text: string;
}

/** Mistakes to point out before creating libraries (empty list = fine). */
export function libraryProblems(drafts: LibraryDraft[], sources: string[]): LibraryProblem[] {
  const on = drafts.filter((d) => d.enabled);
  const out: LibraryProblem[] = [];
  for (const d of on) {
    if (!d.name.trim()) out.push({ kind: d.kind, text: 'Give the library a name.' });
    if (!d.source) out.push({ kind: d.kind, text: sources.length ? 'Pick a source.' : 'Add a source first.' });
    else if (!sources.includes(d.source)) out.push({ kind: d.kind, text: `No source named ${d.source}.` });
  }
  const names = on.map((d) => d.name.trim().toLowerCase());
  for (const d of on) if (d.name.trim() && names.filter((n) => n === d.name.trim().toLowerCase()).length > 1) out.push({ kind: d.kind, text: 'Two libraries cannot share a name.' });
  // Two libraries that both take everything in one source would fight over every file.
  const whole = on.filter((d) => d.source && !cleanPrefix(d.prefix));
  for (const d of whole) {
    if (whole.some((o) => o !== d && o.source === d.source)) out.push({ kind: d.kind, text: `Several libraries take all of ${d.source}. Give each its own folder.` });
  }
  return out;
}

/** A TMDB key is a 32-character hex key (v3) or a long JWT read token (v4). Empty is fine: it is optional. */
export function validateTmdbKey(k: string): string | null {
  const key = k.trim();
  if (!key) return null;
  if (/\s/.test(key)) return 'A key has no spaces.';
  if (/^[0-9a-f]{32}$/i.test(key) || /^eyJ[\w-]+\.[\w-]+\.[\w-]+$/.test(key)) return null;
  return 'That does not look like a TMDB key (32 letters and digits, or a long read token).';
}
