// Helpers for the bring-your-own-LLM features (see docs/api.md, "AI").

/** The rules the model produced (the same shape as smart-collection rules). */
export interface AiRules {
  kind?: 'movie' | 'show';
  genres?: string[];
  yearMin?: number;
  yearMax?: number;
  ratingMin?: number;
  ratingMax?: number;
  addedWithinDays?: number;
  networks?: string[];
  keywords?: string[];
  status?: string[];
  watched?: 'watched' | 'unwatched' | 'in-progress';
  titleRegex?: string;
  tmdbCollection?: string;
  sort?: string;
  limit?: number;
}

const WATCHED: Record<NonNullable<AiRules['watched']>, string> = { watched: 'Watched', unwatched: 'Not watched yet', 'in-progress': 'In progress' };
const SORTS: Record<string, string> = { added: 'Recently added', title: 'By title', year: 'Newest first', 'year-asc': 'Oldest first', rating: 'Best rated', random: 'Shuffled' };

/** Short labels for what a rule set filters on, for chips under the search box. */
export function describeRules(r: AiRules | null | undefined): string[] {
  if (!r) return [];
  const out: string[] = [];
  if (r.kind) out.push(r.kind === 'movie' ? 'Movies' : 'Shows');
  if (r.genres?.length) out.push(r.genres.join(' or '));
  if (r.yearMin !== undefined && r.yearMax !== undefined) out.push(r.yearMin === r.yearMax ? String(r.yearMin) : `${r.yearMin}–${r.yearMax}`);
  else if (r.yearMin !== undefined) out.push(`${r.yearMin} or later`);
  else if (r.yearMax !== undefined) out.push(`${r.yearMax} or earlier`);
  if (r.ratingMin !== undefined) out.push(`Rated ${r.ratingMin}+`);
  if (r.ratingMax !== undefined) out.push(`Rated up to ${r.ratingMax}`);
  if (r.addedWithinDays !== undefined) out.push(`Added in the last ${r.addedWithinDays} days`);
  if (r.networks?.length) out.push(r.networks.join(' or '));
  if (r.keywords?.length) out.push(`“${r.keywords.join(', ')}”`);
  if (r.status?.length) out.push(r.status.join(' or '));
  if (r.watched) out.push(WATCHED[r.watched]);
  if (r.titleRegex) out.push(`Title matches ${r.titleRegex}`);
  if (r.tmdbCollection) out.push(r.tmdbCollection);
  if (r.sort && SORTS[r.sort]) out.push(SORTS[r.sort]);
  return out;
}

// ---- subtitles ----------------------------------------------------------------------------

export interface TrackProgress {
  state: 'running' | 'done' | 'failed';
  /** 0..1 */
  progress: number;
  error?: string;
}

/** What the server says about a generated track, from the headers of its WebVTT response. */
export function parseTrackHeaders(get: (name: string) => string | null): TrackProgress {
  const raw = get('x-tachyon-ai-state');
  const state = raw === 'done' || raw === 'failed' ? raw : 'running';
  const p = Number(get('x-tachyon-ai-progress'));
  const error = get('x-tachyon-ai-error') ?? undefined;
  return { state, progress: Number.isFinite(p) ? Math.min(1, Math.max(0, p)) : state === 'done' ? 1 : 0, ...(error ? { error } : {}) };
}

/** Milliseconds until the next look at a generating track; null when there is nothing more to wait for. */
export function nextPollMs(t: TrackProgress | undefined, attempt: number): number | null {
  if (t && (t.state === 'done' || t.state === 'failed')) return null;
  return Math.min(8000, 2500 + attempt * 500);
}

export function progressLabel(t: TrackProgress | undefined): string {
  if (!t) return '';
  if (t.state === 'failed') return 'failed';
  if (t.state === 'done') return 'ready';
  return `${Math.round(t.progress * 100)}%`;
}

export interface Language {
  code: string;
  iso3: string;
  name: string;
}

/** Languages to offer under "Translate to": the preferred one first, then the rest by name; the
 *  language of the track being translated is left out. */
export function translateTargets(languages: Language[], preferred: string | null | undefined, sourceLanguage: string | null | undefined): Language[] {
  const src = (sourceLanguage ?? '').toLowerCase();
  const rest = languages.filter((l) => l.code !== src && l.iso3 !== src && l.name.toLowerCase() !== src);
  const pref = rest.find((l) => l.code === preferred);
  const others = rest.filter((l) => l !== pref).sort((a, b) => a.name.localeCompare(b.name));
  return pref ? [pref, ...others] : others;
}

// ---- review queue -------------------------------------------------------------------------

export interface ProposalDetail {
  action: 'match' | 'create' | 'none';
  titleId?: number;
  titleName?: string;
  kind?: string;
  name?: string;
  year?: number | null;
  show?: { name: string; year?: number | null };
  season?: number;
  episode?: number;
  episodeName?: string;
}

const code = (s?: number, e?: number) => (s !== undefined && e !== undefined ? `S${String(s).padStart(2, '0')}E${String(e).padStart(2, '0')}` : '');
const yr = (y?: number | null) => (y ? ` (${y})` : '');

/** One line saying what accepting a proposal does. */
export function proposalSummary(p: ProposalDetail): string {
  if (p.action === 'none') return 'No suggestion: the model could not tell';
  if (p.action === 'match') return p.season !== undefined ? `Link to ${p.titleName ?? 'the show'} ${code(p.season, p.episode)}` : `Link to ${p.titleName ?? 'the title'}`;
  if (p.kind === 'movie') return `Create the movie ${p.name ?? ''}${yr(p.year)} and link`;
  return `Create ${p.show?.name ?? 'the show'}${yr(p.show?.year)} ${code(p.season, p.episode)} and link`;
}

export type ConfidenceTone = 'ok' | 'warn' | 'bad';

export function confidenceTone(c: number): ConfidenceTone {
  return c >= 0.85 ? 'ok' : c >= 0.6 ? 'warn' : 'bad';
}

export function confidenceLabel(c: number): string {
  return `${Math.round(c * 100)}% ${c >= 0.85 ? 'sure' : c >= 0.6 ? 'fairly sure' : 'unsure'}`;
}

export const REASONS: Record<string, string> = {
  unmatched: 'Not matched',
  misfiled: 'Looks mis-filed',
  'low-confidence': 'Weak match',
};

// ---- budgets ------------------------------------------------------------------------------

export function budgetPercent(used: number, budget: number | null): number {
  if (budget === null) return 0;
  if (budget <= 0) return 100;
  return Math.min(100, (used / budget) * 100);
}

export function formatUsage(used: number, budget: number | null, unit: string): string {
  const n = (v: number) => v.toLocaleString('en-US');
  return budget === null ? `${n(used)} ${unit}, no limit` : `${n(used)} of ${n(budget)} ${unit}`;
}
