import { showValue } from './pages/Settings';
import type { ServerSection, SettingChange, SettingItem, SettingValue } from './types';

/** The groups of the Server settings page, in the order they are shown. */
export const SECTIONS: { id: ServerSection; title: string; about: string }[] = [
  { id: 'playback', title: 'Playback and streaming', about: 'Transcoding, hardware encoders, remote workers and bitrate limits.' },
  { id: 'sources', title: 'Sources and read-ahead', about: 'How files are fetched from your sources while they play, and how often sources are re-read.' },
  { id: 'jobs', title: 'Background jobs', about: 'Probing, previews, markers, tagging, health checks and database backups.' },
  { id: 'livetv', title: 'Live TV', about: 'Guide refresh, recording padding and the built-in channels picture.' },
  { id: 'email', title: 'Email', about: 'Signing in by email.' },
  { id: 'security', title: 'Security', about: 'Sign-in lifetime, shared keys and trusted proxies.' },
  { id: 'library', title: 'Library and metadata', about: 'Where titles get their names, posters, ratings and ages.' },
  { id: 'general', title: 'General', about: 'The server name, discovery, updates and remote access.' },
];

/** Every word of the search must be in the setting's name, key or explanation. */
export function matchesSearch(s: Pick<SettingItem, 'key' | 'label' | 'description'>, query: string): boolean {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const text = `${s.label} ${s.key.replace(/_/g, ' ')} ${s.key} ${s.description}`.toLowerCase();
  return words.every((w) => text.includes(w));
}

/** The settings of each section that match the search; sections with none are left out. */
export function bySection(items: SettingItem[], query: string): { id: ServerSection; title: string; about: string; items: SettingItem[] }[] {
  const hits = items.filter((s) => matchesSearch(s, query));
  return SECTIONS.map((sec) => ({ ...sec, items: hits.filter((s) => (s.section ?? 'general') === sec.id) })).filter((sec) => sec.items.length > 0);
}

/** One history line in words: "8 to 16", or only "changed" for a key or password. */
export function changeText(c: Pick<SettingChange, 'secret' | 'old' | 'new' | 'action'>): string {
  if (c.secret) return 'changed';
  const v = (x: SettingValue) => showValue(x);
  if (c.action === 'reset') return `back to the default (${v(c.new)})`;
  return `${v(c.old)} to ${v(c.new)}`;
}

/** What stays in tachyon.toml, and why: shown read-only on the page. */
export const FILE_ONLY: { key: string; note: string }[] = [
  { key: 'database_url', note: 'The server needs it to reach the database, so it cannot live there.' },
  { key: 'listen', note: 'The address and port are read before anything else starts.' },
  { key: 'cache_dir', note: 'The data folder. Move it from Settings, Storage.' },
  { key: 'web_dir', note: 'Where the web app is served from.' },
  { key: 'token_key', note: 'Signs sign-in tokens; changing it signs everyone out.' },
  { key: 'art_dir, trickplay_dir, transcode_dir, live_dir, recordings_dir', note: 'Folders, read before the database is.' },
];
