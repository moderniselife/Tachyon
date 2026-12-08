import { describe, expect, it } from 'vitest';
import { ago } from './LiveTv';

describe('ago', () => {
  const now = Date.parse('2026-12-09T10:00:00Z');
  it('describes refresh times', () => {
    expect(ago(null, now)).toBe('never');
    expect(ago('2026-12-09T09:59:30Z', now)).toBe('just now');
    expect(ago('2026-12-09T09:50:00Z', now)).toBe('10 min ago');
    expect(ago('2026-12-09T07:00:00Z', now)).toBe('3 h ago');
    expect(ago('2026-12-06T10:00:00Z', now)).toBe('3 d ago');
  });
});
