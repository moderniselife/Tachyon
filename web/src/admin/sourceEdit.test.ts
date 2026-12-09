import { describe, expect, it } from 'vitest';
import { buildPatch, draftErrors, fieldError, initialDraft, TUNING_FIELDS } from './sourceEdit';
import type { AdminSource, TuningValue } from './types';

const tv = (value: number | null, def: number | null = value, overridden = false): TuningValue => ({ value, default: def, overridden });

const source = (over: Partial<AdminSource> = {}): AdminSource => ({
  id: '1', name: 'dav', kind: 'http', health: 'healthy', latencyP50Ms: 5, latencyP95Ms: 9, checkedAt: '2026-01-01T00:00:00Z', files: 1, bytes: 1,
  baseUrl: 'https://dav.example/x', root: null, hasAuth: true, maxConnections: 16, startChunkSeconds: null, connections: null,
  tuning: { maxConnections: { value: 16, default: 16, overridden: false }, requestsPerMinute: tv(120), startChunkSeconds: tv(null), slowMs: tv(null), linkCacheSecs: tv(null) },
  webAdded: false, user: null, restartPending: false,
  ...over,
});

const field = (k: string) => TUNING_FIELDS.find((f) => f.key === k)!;

describe('source edit form', () => {
  it('starts from what applies now and sends nothing until something changes', () => {
    const s = source();
    const d = initialDraft(s);
    expect(d.tuning.requestsPerMinute).toBe('120');
    expect(d.tuning.slowMs).toBe('');
    expect(buildPatch(s, d)).toEqual({});
  });

  it('sends only the changed numbers, and null to go back to the config file', () => {
    const s = source();
    const d = initialDraft(s);
    d.tuning.requestsPerMinute = '60';
    d.tuning.slowMs = '4000';
    expect(buildPatch(s, d)).toEqual({ requestsPerMinute: 60, slowMs: 4000 });
    d.tuning.requestsPerMinute = '120'; // equal to the config file's value: no override needed
    const s2 = source({ tuning: { ...s.tuning, requestsPerMinute: tv(60, 120, true) } });
    const d2 = initialDraft(s2);
    d2.tuning.requestsPerMinute = '120';
    expect(buildPatch(s2, d2)).toEqual({ requestsPerMinute: null });
    d2.tuning.requestsPerMinute = '';
    expect(buildPatch(s2, d2)).toEqual({ requestsPerMinute: null });
  });

  it('checks ranges and whole numbers', () => {
    expect(fieldError(field('requestsPerMinute'), '0')).toMatch(/from 1 to 100,000/);
    expect(fieldError(field('requestsPerMinute'), '2.5')).toMatch(/whole/);
    expect(fieldError(field('requestsPerMinute'), 'abc')).toBeTruthy();
    expect(fieldError(field('requestsPerMinute'), '')).toBeNull();
    expect(fieldError(field('startChunkSeconds'), '12.5')).toBeNull();
    expect(fieldError(field('maxConnections'), '300')).toBeTruthy();
  });

  it('config-file sources cannot change address or credentials; web sources can, and the password is write-only', () => {
    const file = source();
    const d = initialDraft(file);
    d.baseUrl = 'https://elsewhere.example';
    d.password = 'x';
    expect(buildPatch(file, d)).toEqual({});

    const web = source({ webAdded: true, user: 'u' });
    const w = initialDraft(web);
    expect(w.password).toBe('');
    expect(buildPatch(web, w)).toEqual({});
    w.baseUrl = 'https://new.example/dav';
    w.password = 'n3w';
    expect(buildPatch(web, w)).toEqual({ baseUrl: 'https://new.example/dav', password: 'n3w' });
    w.clearPassword = true;
    expect(buildPatch(web, w).password).toBeNull();
    w.baseUrl = 'ftp://x';
    expect(draftErrors(web, w).baseUrl).toBeTruthy();
  });
});
