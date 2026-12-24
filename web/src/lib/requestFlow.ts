// The request workflow in words: lifecycle labels, state chips, quotas, and what a person may do.

export type Lifecycle = 'pending' | 'approved' | 'processing' | 'partial' | 'available' | 'declined' | 'failed';

export const lifecycleLabel: Record<Lifecycle, string> = {
  pending: 'Waiting for approval',
  approved: 'Approved',
  processing: 'Downloading',
  partial: 'Partly available',
  available: 'Available',
  declined: 'Declined',
  failed: 'Not found yet',
};

export type Tone = 'ok' | 'warn' | 'bad' | 'muted';

export const lifecycleTone = (l: Lifecycle): Tone => (l === 'available' ? 'ok' : l === 'pending' ? 'warn' : l === 'declined' || l === 'failed' ? 'bad' : 'muted');

/** The lifecycle of an older response that doesn't carry one. */
export function lifecycleOf(status: string, hasParts = false): Lifecycle {
  switch (status) {
    case 'approved': return hasParts ? 'partial' : 'approved';
    case 'searching':
    case 'sent':
    case 'processing': return hasParts ? 'partial' : 'processing';
    case 'partial': return 'partial';
    case 'available': return 'available';
    case 'declined': return 'declined';
    case 'failed': return 'failed';
    default: return 'pending';
  }
}

export interface QuotaState { limit: number; days: number; used: number; remaining: number; restricted: boolean }

/** "2 of 5 movie requests left this week". */
export function quotaText(kind: 'movie' | 'tv', q: QuotaState): string {
  const what = kind === 'movie' ? 'movie requests' : 'season requests';
  const when = q.days === 1 ? 'today' : q.days === 7 ? 'this week' : q.days === 30 || q.days === 31 ? 'this month' : `in ${q.days} days`;
  return `${q.remaining} of ${q.limit} ${what} left ${when}`;
}

/** Lines for the quota notes that apply, skipping types with no limit. */
export function quotaLines(quota: { movie: QuotaState | null; tv: QuotaState | null } | undefined): string[] {
  if (!quota) return [];
  return [quota.movie && quotaText('movie', quota.movie), quota.tv && quotaText('tv', quota.tv)].filter((x): x is string => !!x);
}

/** Whether a quota stops this kind of request. */
export const quotaBlocks = (q: QuotaState | null | undefined): boolean => !!q && q.restricted;

/** A comma-separated list of season numbers ("1, 2, 4"): the numbers, or null when something isn't one. */
export function parseSeasons(text: string): number[] | null {
  const parts = text.split(/[,\s]+/).filter(Boolean);
  if (parts.length === 0) return null;
  const out: number[] = [];
  for (const p of parts) {
    if (!/^\d+$/.test(p)) return null;
    const n = Number(p);
    if (!out.includes(n)) out.push(n);
  }
  return out.sort((a, b) => a - b);
}

/** The chip on a request card for someone: "Requested by joe · Waiting for approval" for managers. */
export function requestChip(i: { lifecycle: Lifecycle; requestedBy?: string | null; mine?: boolean }): string {
  const base = lifecycleLabel[i.lifecycle];
  return i.requestedBy && !i.mine ? `Requested by ${i.requestedBy} · ${base}` : i.mine ? `You requested this · ${base}` : base;
}

/** What the selection in the approval queue can do. */
export function bulkActions(selected: { status: string; canRetry?: boolean }[]): { approve: boolean; decline: boolean; retry: boolean } {
  return {
    approve: selected.length > 0 && selected.every((s) => s.status === 'pending' || s.status === 'declined'),
    decline: selected.length > 0 && selected.every((s) => s.status !== 'declined' && s.status !== 'available'),
    retry: selected.length > 0 && selected.every((s) => !!s.canRetry),
  };
}

/** The body of a decline: the reason only when there is one. */
export const declineBody = (reason: string): { reason?: string } => (reason.trim() ? { reason: reason.trim() } : {});

// ---- notifications ------------------------------------------------------------------------

/** "9+" past nine, nothing for none. */
export const unreadBadge = (n: number): string => (n <= 0 ? '' : n > 9 ? '9+' : String(n));

/** "just now", "5 min ago", "3 h ago", "2 d ago", or the date. */
export function ago(iso: string, now: number = Date.now()): string {
  const s = Math.max(0, Math.round((now - new Date(iso).getTime()) / 1000));
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  if (s < 7 * 86400) return `${Math.floor(s / 86400)} d ago`;
  return new Date(iso).toLocaleDateString();
}

/** The sample a webhook template is checked with in the admin panel: every `{{name}}` filled in, then parsed. */
export function checkTemplate(tpl: string): string | null {
  const filled = tpl.replace(/\{\{\s*(media|request|issue)\s*\}\}/g, '$1').replace(/\{\{\s*[\w.]+\s*\}\}/g, 'x');
  try {
    JSON.parse(filled);
    return null;
  } catch (e) {
    return e instanceof Error ? e.message : 'Not valid JSON';
  }
}

/** How far a request's download is (the server's `progress`); every field but `state` and `label` may be missing. */
export interface RequestProgress {
  state: 'waiting' | 'searching' | 'failed' | 'sent' | 'queued' | 'downloading' | 'copying' | 'available';
  label: string;
  percent?: number | null;
  speedBps?: number | null;
  etaSecs?: number | null;
  /** Series: episodes the request covers that the library has. */
  episodes?: { done: number; total: number } | null;
  /** Something of it waits in the debrid service's own queue and can be started now. */
  canSkipQueue?: boolean;
  parts?: { name: string; state: string; label: string; percent?: number | null; speedBps?: number | null; etaSecs?: number | null }[];
}

/** "about 5 min left", "1 h 20 min left". */
export function etaText(secs: number): string {
  if (secs < 60) return 'under a minute left';
  const min = Math.round(secs / 60);
  if (min < 60) return `${min} min left`;
  const h = Math.floor(min / 60);
  return min % 60 === 0 ? `${h} h left` : `${h} h ${min % 60} min left`;
}

function speedText(bps: number): string {
  const mb = bps / 1_000_000;
  return mb >= 1 ? `${mb.toFixed(mb >= 10 ? 0 : 1)} MB/s` : `${Math.max(1, Math.round(bps / 1000))} KB/s`;
}

/** The line under a request that is on its way: "Downloading · 40% · 20 MB/s · 2 min left". */
export function progressLine(p: RequestProgress): string {
  const bits = [p.label];
  if (p.state === 'downloading' || p.state === 'queued') {
    if (p.percent != null && p.state === 'downloading') bits.push(`${Math.round(p.percent)}%`);
    if (p.speedBps) bits.push(speedText(p.speedBps));
    if (p.etaSecs != null) bits.push(etaText(p.etaSecs));
  }
  return bits.join(' · ');
}

/** "3 of 10 episodes in". */
export function episodesLine(p: RequestProgress): string | null {
  return p.episodes && p.episodes.total > 0 ? `${p.episodes.done} of ${p.episodes.total} episodes in` : null;
}

/** Whether a list should keep refreshing: something in it is on its way to the drive. */
export function isMoving(items: { progress?: RequestProgress | null }[] | undefined): boolean {
  return !!items?.some((r) => r.progress && ['sent', 'queued', 'downloading', 'copying'].includes(r.progress.state));
}
