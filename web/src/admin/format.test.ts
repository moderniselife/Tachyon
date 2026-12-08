import { describe, expect, it } from 'vitest';
import { fmtHeartbeat, hwLabel, videoEncoders, fmtAccess, fmtCount, fmtPercent, fmtRelative, fmtSchedule, fmtUptime, fmtWatch, healthTone, parseLines, pct, ruleSummary } from './format';

describe('admin formatters', () => {
  it('formats uptime at each magnitude', () => {
    expect(fmtUptime(42)).toBe('42s');
    expect(fmtUptime(9 * 60 + 3)).toBe('9m 03s');
    expect(fmtUptime(5 * 3600 + 12 * 60)).toBe('5h 12m');
    expect(fmtUptime(3 * 86400 + 4 * 3600 + 900)).toBe('3d 4h');
    expect(fmtUptime(-5)).toBe('0s');
  });

  it('formats percentages and clamps ratios', () => {
    expect(fmtPercent(null)).toBe('—');
    expect(fmtPercent(4.26)).toBe('4.3%');
    expect(fmtPercent(62.4)).toBe('62%');
    expect(pct(50, 200)).toBe(25);
    expect(pct(500, 200)).toBe(100);
    expect(pct(1, 0)).toBe(0);
    expect(pct(null, 10)).toBe(0);
  });

  it('formats relative times in both directions', () => {
    const now = Date.parse('2026-01-01T12:00:00Z');
    expect(fmtRelative(null, now)).toBe('never');
    expect(fmtRelative('2026-01-01T11:59:50Z', now)).toBe('just now');
    expect(fmtRelative('2026-01-01T11:55:00Z', now)).toBe('5 min ago');
    expect(fmtRelative('2026-01-01T09:00:00Z', now)).toBe('3 h ago');
    expect(fmtRelative('2025-12-30T12:00:00Z', now)).toBe('2 d ago');
    expect(fmtRelative('2026-01-01T12:10:00Z', now)).toBe('in 10 min');
    expect(fmtRelative('nonsense', now)).toBe('—');
  });

  it('formats watch time, counts and schedules', () => {
    expect(fmtWatch(0)).toBe('0 min');
    expect(fmtWatch(45)).toBe('45 min');
    expect(fmtWatch(750)).toBe('12.5 h');
    expect(fmtCount(1234567)).toBe('1,234,567');
    expect(fmtCount(null)).toBe('—');
    expect(fmtSchedule('interval', 21600)).toBe('Every 6 h');
    expect(fmtSchedule('interval', 90)).toBe('Every 90 s');
    expect(fmtSchedule('continuous', null)).toBe('Runs continuously');
    expect(fmtSchedule('manual', null)).toBe('Manual');
  });

  it('describes library access', () => {
    expect(fmtAccess(null, 4)).toBe('All libraries');
    expect(fmtAccess([], 4)).toBe('No libraries');
    expect(fmtAccess(['1', '2'], 4)).toBe('2 of 4 libraries');
    expect(fmtAccess(['1', '2', '3', '4'], 4)).toBe('All libraries');
  });

  it('summarises rules and parses prefix lists', () => {
    expect(ruleSummary({ sources: ['a'], pathPrefixes: ['movies'], excludePrefixes: ['movies/kids'], all: false })).toBe('a in movies except movies/kids');
    expect(ruleSummary({ sources: [], pathPrefixes: [], excludePrefixes: [], all: true })).toBe('everything');
    expect(ruleSummary({ sources: [], pathPrefixes: [], excludePrefixes: [], all: false })).toBe('matches nothing');
    expect(parseLines('/movies/\n tv ,movies\n\n')).toEqual(['movies', 'tv']);
  });

  it('maps health to a tone', () => {
    expect(healthTone('healthy')).toBe('ok');
    expect(healthTone('degraded')).toBe('warn');
    expect(healthTone('down')).toBe('bad');
    expect(healthTone('unknown')).toBe('muted');
  });
});

describe('transcode worker formatters', () => {
  it('formats heartbeat age', () => {
    expect(fmtHeartbeat(0.4)).toBe('just now');
    expect(fmtHeartbeat(7.2)).toBe('7 s ago');
    expect(fmtHeartbeat(300)).toBe('5 min ago');
    expect(fmtHeartbeat(7200)).toBe('2 h ago');
    expect(fmtHeartbeat(-1)).toBe('—');
  });

  it('names hardware paths and lists the useful encoders', () => {
    expect(hwLabel('nvenc')).toBe('NVENC (NVIDIA)');
    expect(hwLabel('none')).toBe('Software (CPU)');
    expect(hwLabel('weird')).toBe('weird');
    expect(videoEncoders(['aac', 'libx264', 'hevc_nvenc', 'h264_nvenc', 'libx265', 'mpeg4'])).toEqual(['h264_nvenc', 'hevc_nvenc', 'libx264', 'libx265']);
  });
});
