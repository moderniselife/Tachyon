import type { LibraryInput, LibraryRule } from './types';

export type Errors<K extends string = string> = Partial<Record<K, string>>;

export function validateLibrary(input: LibraryInput, knownSources: readonly string[]): Errors<'name' | 'rules'> & { ruleErrors: (string | null)[] } {
  const errors: Errors<'name' | 'rules'> & { ruleErrors: (string | null)[] } = { ruleErrors: [] };
  const name = input.name.trim();
  if (!name) errors.name = 'Give the library a name.';
  else if (name.length > 80) errors.name = 'Use 80 characters or fewer.';
  if (!input.rules.length) errors.rules = 'Add at least one rule.';
  errors.ruleErrors = input.rules.map((r: LibraryRule) => {
    if (!r.sources.length && !r.pathPrefixes.length && !r.all) return 'Pick a source or enter a path prefix, or this rule matches nothing.';
    const bad = r.sources.find((s) => !knownSources.includes(s));
    return bad ? `There is no source named ${bad}.` : null;
  });
  return errors;
}

export function hasErrors(e: ReturnType<typeof validateLibrary>): boolean {
  return !!e.name || !!e.rules || e.ruleErrors.some(Boolean);
}

export function validateUsername(name: string): string | null {
  const n = name.trim();
  if (!n) return 'Enter a username.';
  if (n.length > 64) return 'Use 64 characters or fewer.';
  return null;
}

export function validatePassword(password: string): string | null {
  if (password.length < 10) return 'Use at least 10 characters.';
  return null;
}

export function validateProfileName(name: string): string | null {
  const n = name.trim();
  if (!n) return 'Enter a name.';
  if (n.length > 40) return 'Use 40 characters or fewer.';
  return null;
}

/** Number settings: the same bounds the server enforces. */
export function validateNumber(raw: string, opts: { min?: number | null; max?: number | null; int?: boolean }): string | null {
  if (raw.trim() === '') return 'Enter a number.';
  const n = Number(raw);
  if (!isFinite(n)) return 'Enter a number.';
  if (opts.int && !Number.isInteger(n)) return 'Use a whole number.';
  if (opts.min != null && n < opts.min) return `Must be at least ${opts.min}.`;
  if (opts.max != null && n > opts.max) return `Must be at most ${opts.max}.`;
  return null;
}

export function validatePublicUrl(url: string): string | null {
  const u = url.trim();
  if (!u) return null;
  return /^https?:\/\/\S+$/i.test(u) ? null : 'Start with http:// or https://';
}
