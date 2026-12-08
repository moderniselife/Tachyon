import { describe, expect, it } from 'vitest';
import { bannerVisible, installLabel, summarizeNotes } from './update';
import type { UpdateInfo } from './types';

const info = (over: Partial<UpdateInfo> = {}): UpdateInfo => ({
  enabled: true, current: '0.1.0', latest: '0.2.0', updateAvailable: true, url: 'https://example.test', notes: null, checkedAt: null, error: null,
  install: { method: 'docker', command: 'docker compose pull && docker compose up -d', note: '' }, ...over,
});

describe('update banner', () => {
  it('shows for a newer release', () => expect(bannerVisible(info(), null)).toBe(true));
  it('hides when up to date, disabled or unknown', () => {
    expect(bannerVisible(info({ updateAvailable: false }), null)).toBe(false);
    expect(bannerVisible(info({ enabled: false }), null)).toBe(false);
    expect(bannerVisible(info({ latest: null }), null)).toBe(false);
    expect(bannerVisible(undefined, null)).toBe(false);
  });
  it('stays dismissed until an even newer release', () => {
    expect(bannerVisible(info(), '0.2.0')).toBe(false);
    expect(bannerVisible(info({ latest: '0.3.0' }), '0.2.0')).toBe(true);
  });
});

describe('release notes', () => {
  it('drops Markdown clutter and the changelog link', () => {
    expect(summarizeNotes('## What\'s new\n- **Faster** start\n* `HDR` fix\n\nFull Changelog: https://x')).toEqual(["What's new", 'Faster start', 'HDR fix']);
    expect(summarizeNotes(null)).toEqual([]);
    expect(summarizeNotes('a\nb\nc', 2)).toEqual(['a', 'b']);
  });
  it('names the install', () => {
    expect(installLabel('docker')).toBe('Docker Compose');
    expect(installLabel('script')).toMatch(/systemd/);
    expect(installLabel('unknown')).toBe('unknown install');
  });
});
