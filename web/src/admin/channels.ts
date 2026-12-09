/** Types and pure helpers for the Channels admin pages (built-in TV channels). */

export type ChannelKind = 'syndicate-template' | 'single-show' | 'manual' | 'ai';
export type Classification = 'fta' | 'subscription' | 'kids' | 'none';

export const KIND_OPTIONS: { value: ChannelKind; label: string; hint: string }[] = [
  { value: 'syndicate-template', label: 'Template', hint: 'Daily slots drawing on pools of shows, as in a Syndicate channels.toml.' },
  { value: 'single-show', label: 'Single show', hint: 'One show (or a few) on a loop.' },
  { value: 'manual', label: 'Manual', hint: 'A fixed lineup that repeats, as imported from Tunarr.' },
  { value: 'ai', label: 'AI', hint: 'Programmed from a brief you write; the model drafts the template.' },
];

export const CLASSIFICATION_OPTIONS: { value: Classification; label: string; hint: string }[] = [
  { value: 'subscription', label: 'Subscription', hint: 'Anything up to MA 15+ at any time.' },
  { value: 'fta', label: 'Free to air', hint: 'Keeps to broadcast time-zone rules: adult content only late at night.' },
  { value: 'kids', label: 'Kids', hint: 'G and PG only.' },
  { value: 'none', label: 'No rules', hint: 'Ratings are not checked.' },
];

export const kindLabel = (k: string): string => KIND_OPTIONS.find((o) => o.value === k)?.label ?? k;
export const classificationLabel = (c: string): string => CLASSIFICATION_OPTIONS.find((o) => o.value === c)?.label ?? c;

export interface NowPlaying { title: string; label: string; startsAt: string; endsAt: string }

export interface AdminChannel {
  id: number;
  number: number;
  name: string;
  logo: string | null;
  groupTitle: string | null;
  kind: ChannelKind;
  template: Record<string, unknown>;
  config: Record<string, unknown>;
  brief: string | null;
  classification: Classification;
  enabled: boolean;
  active: boolean;
  /** Nothing to air (only flex or missing programmes): the admin shows "empty — add content". */
  empty?: boolean;
  fillerListIds: number[];
  allowFriendServers: boolean;
  origin: string;
  nowPlaying?: NowPlaying | null;
}

export interface FillerList { id: number; name: string; items: number }

export interface RemoteRef { machineIdentifier: string; ratingKey: string; title: string; show?: string | null; season?: number | null; episode?: number | null; durationMs: number; rating?: string | null }

export interface GuideEntry {
  kind: 'content' | 'gap';
  startsAt: string;
  endsAt: string;
  titleId: number | null;
  title: string;
  label: string;
  slot: string | null;
  provisional: boolean;
  remote: RemoteRef | null;
}

export interface ScheduleDay { day: string; provisional: boolean; preview: boolean; items: GuideEntry[] }
export interface ScheduleResponse { channelId: number; number: number; name: string; days: ScheduleDay[] }

export interface TemplateDraft { name: string; classification: Classification; template: Record<string, unknown>; notes: string[]; preview: GuideEntry[] }
export interface LineupSuggestion { number: number; name: string; brief: string; classification: Classification; template: Record<string, unknown>; notes: string[] }

export interface TunarrSummary {
  runId: number; channels: number; created: number; updated: number; skipped: number;
  programmes: number; matched: number; friendServer: number; unmatched: number; flex: number; fillerLists: number;
}
export interface SyndicateSummary { runId: number; created: number; updated: number; skipped: number; warnings: string[] }

export interface ReportItem {
  status: string;
  channel?: number;
  channelName?: string;
  title?: string;
  show?: string | null;
  season?: number | null;
  episode?: number | null;
  year?: number | null;
  by?: string;
  server?: string;
  note?: string;
}
export interface ImportReport {
  id: number;
  source: 'tunarr' | 'syndicate' | string;
  startedAt: string;
  finishedAt: string | null;
  ok: boolean | null;
  summary: Record<string, unknown>;
  matched?: ReportItem[];
  friendServer: ReportItem[];
  unmatched: ReportItem[];
  warnings: ReportItem[];
  channels: ReportItem[];
}

export interface ReplanResult { channelsPlanned: number; channelsSkipped: string[]; daysPlanned: number; provisional: boolean; libraryEmpty: boolean }

// ---- forms --------------------------------------------------------------------------------

export interface ChannelForm {
  number: string;
  name: string;
  logo: string;
  groupTitle: string;
  kind: ChannelKind;
  classification: Classification;
  enabled: boolean;
  allowFriendServers: boolean;
  fillerListIds: number[];
  show: string;
  brief: string;
  templateJson: string;
}

export function emptyForm(nextNumber: number): ChannelForm {
  return { number: String(nextNumber), name: '', logo: '', groupTitle: '', kind: 'syndicate-template', classification: 'subscription', enabled: true, allowFriendServers: false, fillerListIds: [], show: '', brief: '', templateJson: '{\n  "pools": {},\n  "daily": []\n}' };
}

export function formFromChannel(c: AdminChannel): ChannelForm {
  const show = typeof c.config.show === 'string' ? c.config.show : '';
  return {
    number: String(c.number), name: c.name, logo: c.logo ?? '', groupTitle: c.groupTitle ?? '', kind: c.kind, classification: c.classification,
    enabled: c.enabled, allowFriendServers: c.allowFriendServers, fillerListIds: c.fillerListIds, show, brief: c.brief ?? '',
    templateJson: JSON.stringify(c.template ?? {}, null, 2),
  };
}

export type FormErrors = Partial<Record<'number' | 'name' | 'logo' | 'show' | 'brief' | 'templateJson', string>>;

export function validateForm(f: ChannelForm, taken: { id?: number; number: number }[], editingId?: number): FormErrors {
  const e: FormErrors = {};
  const n = Number(f.number);
  if (!/^\d+$/.test(f.number.trim()) || n <= 0) e.number = 'Use a whole number above zero.';
  else if (taken.some((t) => t.number === n && t.id !== editingId)) e.number = 'Another channel already uses this number.';
  if (!f.name.trim()) e.name = 'Give the channel a name.';
  if (f.logo.trim() && !/^(https?:\/\/|\/|data:image\/)/i.test(f.logo.trim())) e.logo = 'Use an http(s) address or upload an image.';
  if (f.kind === 'single-show' && !f.show.trim()) e.show = 'Name the show this channel plays.';
  if (f.kind === 'ai' && !f.brief.trim()) e.brief = 'Describe what the channel should be.';
  if (f.kind === 'syndicate-template' || f.kind === 'ai') {
    try {
      const v: unknown = JSON.parse(f.templateJson || '{}');
      if (typeof v !== 'object' || v === null || Array.isArray(v)) e.templateJson = 'The template must be a JSON object.';
    } catch {
      e.templateJson = 'The template is not valid JSON.';
    }
  }
  return e;
}

/** The body for POST/PATCH. `manual` channels keep their lineup, so config is left alone. */
export function formBody(f: ChannelForm, existing?: AdminChannel): Record<string, unknown> {
  const body: Record<string, unknown> = {
    number: Number(f.number), name: f.name.trim(), logo: f.logo.trim() || null, groupTitle: f.groupTitle.trim() || null,
    kind: f.kind, classification: f.classification, enabled: f.enabled, allowFriendServers: f.allowFriendServers, fillerListIds: f.fillerListIds,
    brief: f.kind === 'ai' || f.brief.trim() ? f.brief.trim() || null : null,
  };
  if (f.kind === 'single-show') body.config = { ...(existing?.config ?? {}), show: f.show.trim() };
  if (f.kind === 'syndicate-template' || (f.kind === 'ai' && f.templateJson.trim())) {
    try { body.template = JSON.parse(f.templateJson || '{}'); } catch { /* validateForm catches this */ }
  }
  return body;
}

/** The lowest unused channel number at or above `from`. */
export function nextNumber(channels: { number: number }[], from = 800): number {
  const used = new Set(channels.map((c) => c.number));
  let n = from;
  while (used.has(n)) n += 1;
  return n;
}

// ---- schedule -----------------------------------------------------------------------------

export function shiftDay(day: string, by: number): string {
  const d = new Date(`${day}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + by);
  return d.toISOString().slice(0, 10);
}

export function durationText(ms: number): string {
  const m = Math.round(ms / 60_000);
  if (m < 1) return 'under a minute';
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
}

export interface Block { left: number; width: number; entry: GuideEntry; minutes: number }

/** Positions airings on a 24 hour bar that starts when the first airing does. */
export function timelineBlocks(items: GuideEntry[]): Block[] {
  if (!items.length) return [];
  const start = new Date(items[0].startsAt).getTime();
  const last = Math.max(...items.map((i) => new Date(i.endsAt).getTime()));
  const span = Math.max(24 * 3_600_000, last - start);
  return items.map((entry) => {
    const s = new Date(entry.startsAt).getTime();
    const e = new Date(entry.endsAt).getTime();
    return { left: ((s - start) / span) * 100, width: Math.max(0.2, ((e - s) / span) * 100), entry, minutes: Math.round((e - s) / 60_000) };
  });
}

export function entryName(e: GuideEntry): string {
  if (e.kind === 'gap') return e.label ? gapText(e.label) : 'Off air';
  return e.title || e.remote?.show || e.remote?.title || 'Untitled';
}

export function gapText(why: string): string {
  switch (why) {
    case 'flex': return 'Flex (slate)';
    case 'missing': return 'Not in the library';
    case 'empty': return 'Nothing to play';
    case 'break': return 'Break';
    case 'zone': return 'Held back by the time-zone rules';
    case 'close': return 'Close';
    default: return 'Off air';
  }
}

// ---- imports ------------------------------------------------------------------------------

export interface ImportCounts { matched: number; friendServer: number; unmatched: number; programmes: number; flex: number; rate: number }

/** Counts from a Tunarr run summary (`counts` is how the server stores them), with the match rate as a percentage. */
export function importCounts(s: TunarrSummary | Record<string, unknown>): ImportCounts {
  const c = (s as { counts?: Record<string, number> }).counts;
  const num = (k: string) => Number((s as Record<string, unknown>)[k] ?? c?.[k === 'friendServer' ? 'friend_server' : k] ?? 0);
  const matched = num('matched');
  const friendServer = num('friendServer');
  const unmatched = num('unmatched');
  const programmes = Number((s as Record<string, unknown>).programmes ?? matched + friendServer + unmatched);
  return { matched, friendServer, unmatched, programmes, flex: Number((s as Record<string, unknown>).flex ?? 0), rate: programmes ? Math.round((matched / programmes) * 1000) / 10 : 0 };
}

export interface ReportGroup { key: string; label: string; count: number; items: ReportItem[] }

/** Groups report items by channel, in channel order. */
export function groupByChannel(items: ReportItem[]): ReportGroup[] {
  const map = new Map<string, ReportGroup>();
  for (const it of items) {
    const key = it.channel != null ? String(it.channel) : it.channelName ?? 'Other';
    const g = map.get(key) ?? { key, label: it.channel != null ? `${it.channel} ${it.channelName ?? ''}`.trim() : key, count: 0, items: [] };
    g.items.push(it);
    g.count += 1;
    map.set(key, g);
  }
  return [...map.values()].sort((a, b) => Number(a.key) - Number(b.key) || a.label.localeCompare(b.label));
}

export function reportItemText(it: ReportItem): string {
  const ep = it.season != null && it.episode != null ? ` S${String(it.season).padStart(2, '0')}E${String(it.episode).padStart(2, '0')}` : '';
  const base = it.show ? `${it.show}${ep}: ${it.title ?? ''}` : `${it.title ?? ''}${it.year ? ` (${it.year})` : ''}`;
  return base.trim() || it.note || 'Untitled';
}

export const MATCH_BY: Record<string, string> = {
  EpisodeTmdb: 'episode TMDB id', ShowIds: 'show id and episode number', PlexGuid: 'Plex guid', PlexKey: 'Plex key', ExternalId: 'external id', ShowEpisode: 'show name and episode number', TitleYear: 'title and year',
};

/** Fit an uploaded image into a small data URL so it can be stored as the channel logo. */
export function fitSize(w: number, h: number, max = 256): { w: number; h: number } {
  const k = Math.min(1, max / Math.max(w, h, 1));
  return { w: Math.max(1, Math.round(w * k)), h: Math.max(1, Math.round(h * k)) };
}
