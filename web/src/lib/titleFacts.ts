import type { TitleFacts } from '../api/types';

function displayName(type: 'language' | 'region', code: string, locale?: string): string {
  try {
    const name = new Intl.DisplayNames(locale ? [locale] : undefined, { type, fallback: 'none' }).of(type === 'region' ? code.toUpperCase() : code);
    if (name) return name;
  } catch {
    /* not a valid code */
  }
  return code.toUpperCase();
}

/** "German" for `de`; the code itself (upper case) if the browser doesn't know it. */
export const languageName = (code: string, locale?: string) => displayName('language', code, locale);
/** "Germany" for `DE`. */
export const countryName = (code: string, locale?: string) => displayName('region', code, locale);

export interface FactRow {
  label: string;
  value: string;
  /** Opens in a new tab. */
  href?: string;
}

const list = (xs: (string | null | undefined)[] | undefined) => (xs ?? []).filter((x): x is string => !!x && x.trim() !== '');

/** The About block's lines: only what is known, in reading order. */
export function factRows(f: TitleFacts | undefined, locale?: string): FactRow[] {
  if (!f) return [];
  const rows: FactRow[] = [];
  const add = (label: string, value: string, href?: string) => value && rows.push({ label, value, href });
  add('Status', f.status?.trim() ?? '');
  const networks = list(f.networks);
  add(networks.length === 1 ? 'Network' : 'Networks', networks.join(', '));
  const studios = list(f.studios);
  add(studios.length === 1 ? 'Studio' : 'Studios', studios.join(', '));
  if (f.originalLanguage) add('Original language', languageName(f.originalLanguage, locale));
  const spoken = list(f.spokenLanguages).filter((c) => c !== f.originalLanguage || list(f.spokenLanguages).length > 1);
  if (spoken.length > 0) add('Spoken languages', spoken.map((c) => languageName(c, locale)).join(', '));
  const countries = list(f.countries);
  add(countries.length === 1 ? 'Country' : 'Countries', countries.map((c) => countryName(c, locale)).join(', '));
  if (f.imdbId) add('IMDb', f.imdbId, `https://www.imdb.com/title/${encodeURIComponent(f.imdbId)}/`);
  if (f.tmdbId) add('TMDB id', String(f.tmdbId));
  return rows;
}

/** The age rating to show: the first of the preferred countries that has one, else US, GB, then any. */
export function pickCertification(certs: Record<string, string> | undefined, preferred: string[] = []): string | null {
  if (!certs) return null;
  for (const c of [...preferred, 'US', 'GB']) {
    const v = certs[c.toUpperCase()];
    if (v) return v;
  }
  return Object.values(certs).find((v) => !!v) ?? null;
}

/** The browser's country (en-AU gives AU), for choosing an age rating. */
export function browserRegion(lang: string = typeof navigator === 'undefined' ? '' : navigator.language): string[] {
  const region = lang.split('-')[1];
  return region ? [region.toUpperCase()] : [];
}
