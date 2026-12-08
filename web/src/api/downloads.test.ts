import { describe, expect, it } from 'vitest';
import { daysLeft, estimateBytes, isActive, QUALITIES, QUALITY_ORDER, saveTarget, stateLabel, type Download } from './downloads';

const job = (over: Partial<Download> = {}): Download => ({
  id: '7',
  titleId: '42',
  kind: 'episode',
  title: 'Breaking Bad',
  subtitle: 'S01E02 · Cat in the Bag',
  art: null,
  year: 2008,
  quality: 'medium',
  requestedQuality: 'medium',
  state: 'ready',
  progress: 1,
  sizeBytes: 900_000_000,
  estimatedBytes: 950_000_000,
  durationMs: 2_820_000,
  fileUrl: '/api/v1/downloads/7/file?token=abc',
  subtitles: [],
  error: null,
  createdAt: '2026-12-01T10:00:00Z',
  readyAt: '2026-12-01T10:05:00Z',
  expiresAt: '2026-12-08T10:05:00Z',
  reasons: [],
  ...over,
});

describe('quality ladder', () => {
  it('lists original first, then high to low', () => {
    expect(QUALITY_ORDER).toEqual(['original', 'high', 'medium', 'low']);
    expect(QUALITIES.low.label).toBe('Low');
  });
  it('estimates sizes like the server does', () => {
    // 1h at 1.5 Mbps video + 96 kbps audio, plus 3% overhead
    expect(estimateBytes('low', 3_600_000)).toBe(Math.round(((1596 * 1000) / 8) * 3600 * 1.03));
    expect(estimateBytes('high', 3_600_000)!).toBeGreaterThan(estimateBytes('medium', 3_600_000)!);
    expect(estimateBytes('medium', 3_600_000)!).toBeGreaterThan(estimateBytes('low', 3_600_000)!);
    expect(estimateBytes('original', 3_600_000, 5_000_000_000)).toBe(5_000_000_000);
    expect(estimateBytes('original', 3_600_000)).toBeNull();
    expect(estimateBytes('low', null)).toBeNull();
  });
});

describe('job helpers', () => {
  it('knows what is still being made', () => {
    expect(isActive({ state: 'queued' })).toBe(true);
    expect(isActive({ state: 'preparing' })).toBe(true);
    expect(isActive({ state: 'ready' })).toBe(false);
    expect(isActive({ state: 'failed' })).toBe(false);
  });
  it('words the state', () => {
    expect(stateLabel({ state: 'queued', progress: 0, error: null })).toBe('Waiting in line');
    expect(stateLabel({ state: 'preparing', progress: 0.426, error: null })).toBe('Preparing 43%');
    expect(stateLabel({ state: 'failed', progress: 0, error: 'the download cache is full' })).toBe('Failed: the download cache is full');
  });
  it('saves a ready file under a readable name, with the token in the URL', () => {
    const t = saveTarget(job())!;
    expect(t.href).toContain('/api/v1/downloads/7/file');
    expect(t.href).toContain('token=abc');
    expect(t.filename).toBe('Breaking Bad - S01E02 · Cat in the Bag (Medium).mp4');
    expect(saveTarget(job({ state: 'preparing', fileUrl: null }))).toBeNull();
    expect(saveTarget(job({ title: 'Alien: Resurrection?', subtitle: null, quality: 'original' }))!.filename).toBe('Alien Resurrection.mp4');
  });
  it('counts the days before the server may drop its copy', () => {
    const now = Date.parse('2026-12-05T10:05:00Z');
    expect(daysLeft(job(), now)).toBe(3);
    expect(daysLeft(job({ expiresAt: null }), now)).toBeNull();
    expect(daysLeft(job(), Date.parse('2026-12-20T00:00:00Z'))).toBe(0);
  });
});
