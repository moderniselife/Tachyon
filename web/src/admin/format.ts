import type { Health, LogLevel, Method } from './types';

/** "3d 4h", "5h 12m", "9m 03s", "42s" */
export function fmtUptime(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${String(m).padStart(2, '0')}m`;
  if (m > 0) return `${m}m ${String(s % 60).padStart(2, '0')}s`;
  return `${s}s`;
}

/** "62%" (one decimal under 10%), "—" when unknown */
export function fmtPercent(p: number | null | undefined): string {
  if (p == null || !isFinite(p)) return '—';
  return p < 10 && p > 0 ? `${p.toFixed(1)}%` : `${Math.round(p)}%`;
}

export function pct(part: number | null | undefined, whole: number | null | undefined): number {
  if (!part || !whole || whole <= 0) return 0;
  return Math.max(0, Math.min(100, (part / whole) * 100));
}

/** "just now", "5 min ago", "3 h ago", "2 d ago"; future times read "in 5 min". */
export function fmtRelative(iso: string | null | undefined, now: number = Date.now()): string {
  if (!iso) return 'never';
  const t = Date.parse(iso);
  if (!isFinite(t)) return '—';
  const diff = Math.round((t - now) / 1000);
  const abs = Math.abs(diff);
  const unit = abs < 45 ? null : abs < 3600 ? [Math.round(abs / 60), 'min'] : abs < 86400 ? [Math.round(abs / 3600), 'h'] : [Math.round(abs / 86400), 'd'];
  if (!unit) return diff > 5 ? 'in a few seconds' : 'just now';
  return diff < 0 ? `${unit[0]} ${unit[1]} ago` : `in ${unit[0]} ${unit[1]}`;
}

export function fmtDateTime(iso: string | null | undefined): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (isNaN(d.getTime())) return '—';
  return d.toLocaleString('en-GB', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hour12: false });
}

/** "14:05:09.123" */
export function fmtLogTime(iso: string): string {
  const d = new Date(iso);
  if (isNaN(d.getTime())) return iso;
  const p = (n: number, w = 2) => String(n).padStart(w, '0');
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}.${p(d.getMilliseconds(), 3)}`;
}

/** "Mon 3", "3 Mar" labels for the activity chart axis. */
export function fmtDay(day: string, style: 'short' | 'long' = 'short'): string {
  const d = new Date(`${day}T00:00:00Z`);
  if (isNaN(d.getTime())) return day;
  return style === 'short'
    ? d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', timeZone: 'UTC' })
    : d.toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' });
}

/** Hours and minutes of watch time: "12.5 h", "45 min" */
export function fmtWatch(minutes: number): string {
  if (!minutes || minutes < 1) return '0 min';
  if (minutes < 60) return `${Math.round(minutes)} min`;
  const h = minutes / 60;
  return `${h >= 100 ? Math.round(h) : h.toFixed(1)} h`;
}

export function fmtCount(n: number | null | undefined): string {
  return n == null ? '—' : n.toLocaleString('en-US');
}

/** "every 12 h", "every 30 min", "continuous" */
export function fmtSchedule(schedule: string, intervalSecs: number | null): string {
  if (schedule === 'continuous') return 'Runs continuously';
  if (schedule === 'manual' || !intervalSecs) return 'Manual';
  if (intervalSecs % 3600 === 0) return `Every ${intervalSecs / 3600} h`;
  if (intervalSecs % 60 === 0) return `Every ${intervalSecs / 60} min`;
  return `Every ${intervalSecs} s`;
}

export const METHOD_LABEL: Record<Method, string> = { direct: 'Direct play', remux: 'Remux', transcode: 'Transcode' };

export function methodLabel(m: string): string {
  return METHOD_LABEL[m as Method] ?? m;
}

export type Tone = 'ok' | 'warn' | 'bad' | 'muted' | 'accent';

export function healthTone(h: Health): Tone {
  return h === 'healthy' ? 'ok' : h === 'degraded' ? 'warn' : h === 'down' ? 'bad' : 'muted';
}

export function methodTone(m: Method): Tone {
  return m === 'direct' ? 'ok' : m === 'remux' ? 'accent' : 'warn';
}

export function levelTone(l: LogLevel): Tone {
  return l === 'ERROR' ? 'bad' : l === 'WARN' ? 'warn' : l === 'INFO' ? 'accent' : 'muted';
}

/** Who can see what: "All libraries", "2 of 3 libraries", "No libraries" */
export function fmtAccess(ids: string[] | null, total: number): string {
  if (ids === null) return 'All libraries';
  if (ids.length === 0) return 'No libraries';
  if (ids.length >= total && total > 0) return 'All libraries';
  return `${ids.length} of ${total} ${total === 1 ? 'library' : 'libraries'}`;
}

/** Rules as one line: "webdav-a: movies, films/4k (not movies/kids)" */
export function ruleSummary(r: { sources: string[]; pathPrefixes: string[]; excludePrefixes: string[]; all: boolean }): string {
  const parts: string[] = [];
  if (r.all && !r.sources.length && !r.pathPrefixes.length) parts.push('everything');
  if (r.sources.length) parts.push(r.sources.join(', '));
  if (r.pathPrefixes.length) parts.push(`${r.sources.length ? 'in ' : ''}${r.pathPrefixes.join(', ')}`);
  if (r.excludePrefixes.length) parts.push(`except ${r.excludePrefixes.join(', ')}`);
  return parts.join(' ') || 'matches nothing';
}

/** Splits a textarea into trimmed non-empty lines, without duplicates or edge slashes. */
export function parseLines(text: string): string[] {
  const out: string[] = [];
  for (const raw of text.split(/[\n,]/)) {
    const s = raw.trim().replace(/^\/+|\/+$/g, '').trim();
    if (s && !out.includes(s)) out.push(s);
  }
  return out;
}

export function initials(name: string): string {
  return name.trim().slice(0, 1).toUpperCase() || '?';
}

/** "3 s ago" style age for a heartbeat given as seconds since it arrived. */
export function fmtHeartbeat(agoSecs: number): string {
  if (!Number.isFinite(agoSecs) || agoSecs < 0) return '—';
  if (agoSecs < 1.5) return 'just now';
  if (agoSecs < 90) return `${Math.round(agoSecs)} s ago`;
  if (agoSecs < 5400) return `${Math.round(agoSecs / 60)} min ago`;
  return `${Math.round(agoSecs / 3600)} h ago`;
}

/** Hardware path of a worker for display. */
export function hwLabel(hw: string): string {
  return { none: 'Software (CPU)', vaapi: 'VAAPI', qsv: 'Quick Sync', nvenc: 'NVENC (NVIDIA)' }[hw] ?? hw;
}

/** The video encoders of a worker worth showing: hardware ones first, then x264/x265. */
export function videoEncoders(encoders: string[]): string[] {
  const wanted = encoders.filter((e) => /^(h264|hevc)_(nvenc|vaapi|qsv)$|^libx26[45]$/.test(e));
  return wanted.sort((a, b) => Number(/^lib/.test(a)) - Number(/^lib/.test(b)) || a.localeCompare(b));
}
