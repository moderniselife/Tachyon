import type { AdminSource, SourceTuning } from './types';

export type TuningKey = keyof SourceTuning;

export interface TuningField {
  key: TuningKey;
  label: string;
  unit: string;
  help: string;
  /** Whether a saved change applies at once or after a restart. */
  live: boolean;
  min: number;
  max: number;
  int: boolean;
  /** What a blank field means. */
  blank: string;
}

/** The numbers a source can be tuned with, in the order the form shows them. */
export const TUNING_FIELDS: TuningField[] = [
  {
    key: 'requestsPerMinute',
    label: 'Requests per minute',
    unit: 'per minute',
    help: 'Stay under your provider’s limit; going over can get an account banned. Indexing and library scans use at most half.',
    live: true,
    min: 1,
    max: 100000,
    int: true,
    blank: 'No limit',
  },
  {
    key: 'maxConnections',
    label: 'Connections',
    unit: 'at once',
    help: 'The most connections open to this source at once, shared by every stream and scan.',
    live: false,
    min: 1,
    max: 256,
    int: true,
    blank: '16',
  },
  {
    key: 'startChunkSeconds',
    label: 'Start chunk',
    unit: 'seconds',
    help: 'Seconds of each file saved after its header, so playback can start while the first request to this source is still on its way.',
    live: true,
    min: 0,
    max: 600,
    int: false,
    blank: 'Server default',
  },
  {
    key: 'slowMs',
    label: 'Slow after',
    unit: 'milliseconds',
    help: 'When the time to the first byte is usually above this, the source is shown as degraded.',
    live: true,
    min: 100,
    max: 600000,
    int: true,
    blank: '8000',
  },
  {
    key: 'linkCacheSecs',
    label: 'Keep download links for',
    unit: 'seconds',
    help: 'For sources that answer with a redirect to a download link: how long to keep using that link before asking again. 0 asks every time.',
    live: true,
    min: 0,
    max: 604800,
    int: true,
    blank: '1800',
  },
];

export interface SourceDraft {
  tuning: Record<TuningKey, string>;
  baseUrl: string;
  user: string;
  /** Typed password; empty means keep the saved one. */
  password: string;
  clearPassword: boolean;
}

const text = (n: number | null | undefined): string => (n === null || n === undefined ? '' : String(n));

export function initialDraft(s: AdminSource): SourceDraft {
  const t = s.tuning;
  return {
    tuning: {
      requestsPerMinute: text(t.requestsPerMinute.value),
      maxConnections: text(t.maxConnections.value),
      startChunkSeconds: text(t.startChunkSeconds.value),
      slowMs: text(t.slowMs.value),
      linkCacheSecs: text(t.linkCacheSecs.value),
    },
    baseUrl: s.baseUrl ?? '',
    user: s.user ?? '',
    password: '',
    clearPassword: false,
  };
}

export function fieldError(f: TuningField, raw: string): string | null {
  const v = raw.trim();
  if (!v) return null;
  const n = Number(v);
  if (!Number.isFinite(n)) return 'Enter a number.';
  if (f.int && !Number.isInteger(n)) return 'Use a whole number.';
  if (n < f.min || n > f.max) return `Use a number from ${f.min.toLocaleString('en-US')} to ${f.max.toLocaleString('en-US')}.`;
  return null;
}

export function draftErrors(s: AdminSource, d: SourceDraft): Record<string, string> {
  const out: Record<string, string> = {};
  for (const f of TUNING_FIELDS) {
    const e = fieldError(f, d.tuning[f.key]);
    if (e) out[f.key] = e;
  }
  if (s.webAdded && s.kind === 'http' && !/^https?:\/\/\S{3,}$/.test(d.baseUrl.trim())) out.baseUrl = 'Start with http:// or https://.';
  return out;
}

/** Only what changed. A blank number, or one equal to the config file's, goes back to the config file's value (null). */
export function buildPatch(s: AdminSource, d: SourceDraft): Record<string, unknown> {
  const patch: Record<string, unknown> = {};
  const start = initialDraft(s);
  for (const f of TUNING_FIELDS) {
    const raw = d.tuning[f.key].trim();
    if (raw === start.tuning[f.key].trim()) continue;
    const cur = s.tuning[f.key];
    patch[f.key] = raw === '' || Number(raw) === cur.default ? null : Number(raw);
  }
  if (s.webAdded) {
    if (d.baseUrl.trim() !== start.baseUrl) patch.baseUrl = d.baseUrl.trim();
    if (d.user.trim() !== start.user) patch.user = d.user.trim();
    if (d.clearPassword) patch.password = null;
    else if (d.password) patch.password = d.password;
  }
  return patch;
}
