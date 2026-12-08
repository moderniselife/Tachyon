// Update notice helpers: when to show the banner, and how to word it.
import type { UpdateInfo } from './types';

export const DISMISS_KEY = 'tachyon.update.dismissed';

/** Show the banner when a newer release exists and the admin has not dismissed that version. */
export function bannerVisible(u: UpdateInfo | undefined, dismissed: string | null): boolean {
  return !!u && u.enabled && u.updateAvailable && !!u.latest && u.latest !== dismissed;
}

/** The first few lines of the release notes, without Markdown clutter. */
export function summarizeNotes(notes: string | null, maxLines = 6): string[] {
  if (!notes) return [];
  return notes
    .split(/\r?\n/)
    .map((l) => l.replace(/^#+\s*/, '').replace(/^[-*]\s+/, '').replace(/\*\*|__|`/g, '').trim())
    .filter((l) => l && !/^full changelog/i.test(l))
    .slice(0, maxLines);
}

export function installLabel(m: UpdateInfo['install']['method']): string {
  return m === 'docker' ? 'Docker Compose' : m === 'script' ? 'install script (systemd)' : 'unknown install';
}
