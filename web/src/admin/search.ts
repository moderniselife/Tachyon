import { NAV, type AdminPage } from './nav';
import type { SettingItem } from './types';

/** Which page shows each group of server settings. */
export const SETTING_PAGE: Record<SettingItem['group'], string> = {
  general: '/admin/settings',
  library: '/admin/settings',
  keys: '/admin/settings',
  remote: '/admin/remote',
  health: '/admin/health',
  streaming: '/admin/sources',
  playback: '/admin/playback',
  analysis: '/admin/playback',
  livetv: '/admin/livetv',
  backups: '/admin/settings',
  configbackup: '/admin/server-settings',
};

export const settingAnchor = (key: string) => `setting-${key}`;

export interface FoundSetting {
  key: string;
  label: string;
  /** The page it is on, in words. */
  where: string;
  to: string;
}

export interface Found {
  groups: { label: string; pages: AdminPage[] }[];
  settings: FoundSetting[];
}

const PAGE_LABEL = new Map(NAV.flatMap((g) => g.pages).map((p) => [p.to, p.label]));

/** Every page when nothing is typed; otherwise the pages and server settings that contain all the words. */
export function findInAdmin(query: string, settings: Pick<SettingItem, 'key' | 'label' | 'group' | 'description'>[] = []): Found {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const has = (text: string) => words.every((w) => text.toLowerCase().includes(w));
  const groups = NAV.map((g) => ({ label: g.label || 'Overview', pages: g.pages.filter((p) => has(`${g.label} ${p.label} ${p.words ?? ''}`)) })).filter((g) => g.pages.length > 0);
  if (!words.length) return { groups, settings: [] };
  const hits = settings.filter((s) => has(`${s.label} ${s.key.replace(/_/g, ' ')} ${s.description}`));
  // A word in the name beats one buried in the description.
  const rank = (s: { label: string }) => (has(s.label) ? 0 : 1);
  return {
    groups,
    settings: hits
      .sort((a, b) => rank(a) - rank(b))
      .slice(0, 8)
      .map((s) => ({ key: s.key, label: s.label, where: PAGE_LABEL.get(SETTING_PAGE[s.group]) ?? 'Settings', to: `${SETTING_PAGE[s.group]}#${settingAnchor(s.key)}` })),
  };
}
