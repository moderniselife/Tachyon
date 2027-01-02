/** The admin panel's pages, grouped the way the sidebar, the phone menu and Find show them. */

export type BadgeKey = 'playing' | 'sources' | 'review' | 'languages' | 'requests' | 'health';

export interface AdminPage {
  to: string;
  label: string;
  /** Path data for the page's own 24 px icon. */
  icon: string;
  end?: boolean;
  badge?: BadgeKey;
  /** Other words people look for this page by. */
  words?: string;
}

export interface NavGroup {
  id: string;
  /** The first group has no heading. */
  label: string;
  pages: AdminPage[];
}

const ring = (x: number, y: number, r: number) => `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;
const box = (x: number, y: number, w: number, h: number) => `M${x} ${y}h${w}v${h}h${-w}z`;

export const NAV: NavGroup[] = [
  {
    id: 'overview',
    label: '',
    pages: [
      { to: '/admin', end: true, label: 'Dashboard', words: 'home overview system cpu memory', icon: box(4, 4, 7, 9) + box(13, 4, 7, 5) + box(13, 11, 7, 9) + box(4, 15, 7, 5) },
      { to: '/admin/now-playing', label: 'Now Playing', badge: 'playing', words: 'streams sessions watching', icon: `${ring(12, 12, 8.5)}M10 8.5l5 3.5-5 3.5z` },
      { to: '/admin/activity', label: 'Activity', words: 'history plays statistics', icon: 'M4 20V10M10 20V4M16 20v-7M22 20H2' },
    ],
  },
  {
    id: 'library',
    label: 'Library',
    pages: [
      { to: '/admin/libraries', label: 'Libraries', words: 'rules folders unassigned', icon: 'M5 4v16M10 4v16M15 5l4 .8-3 14.2-4-.8' },
      { to: '/admin/collections', label: 'Collections', words: 'smart badges rows', icon: `${box(4, 9, 16, 11)}M6.5 6h11M9 3h6` },
      { to: '/admin/sources', label: 'Sources', badge: 'sources', words: 'webdav debrid sync connections', icon: `${box(3, 4, 18, 6.5)}${box(3, 13.5, 18, 6.5)}M7 7.2h.01M7 16.8h.01` },
      { to: '/admin/copies', label: 'Copies', words: 'local media download disk', icon: 'M12 3v11M8 10.5l4 4 4-4M4 16v4h16v-4' },
    ],
  },
  {
    id: 'cleanup',
    label: 'Clean up',
    pages: [
      { to: '/admin/review', label: 'Review', badge: 'review', words: 'match unmatched assistant', icon: 'M4 7h9M4 12h6M4 17h5M13 16l2.7 2.7L21 13' },
      { to: '/admin/languages', label: 'Languages', badge: 'languages', words: 'english dub audio hide', icon: 'M3 6h10M8 3v3M11 6c-1 5-4 8-8 9.5M5.5 9.5c1.5 2.5 4 4.5 6.5 5.5M12.5 21l4.25-10L21 21M14 17.5h5.5' },
      { to: '/admin/duplicates', label: 'Duplicates', words: 'space redundant', icon: `${box(8, 8, 12, 12)}M16 8V4H4v12h4` },
    ],
  },
  {
    id: 'requests',
    label: 'Requests',
    pages: [
      { to: '/admin/requests', label: 'Requests', badge: 'requests', words: 'approve indexer quality seerr download client', icon: 'M4 13v7h16v-7M4 13l3-8h10l3 8M4 13h5l1 2.5h4l1-2.5h5' },
      { to: '/admin/indexers', label: 'Indexers', words: 'trackers torrent sites prowlarr jackett search schrodrive', icon: `${ring(10.5, 10.5, 6.5)}M15.5 15.5l5 5M7.5 10.5h6` },
      { to: '/admin/downloads', label: 'Downloads', words: 'torrents schrodrive seeding ratio private trackers magnet vpn proxy wireguard openvpn leak', icon: `${ring(12, 12, 8.5)}M12 7.5v8M8.5 12.5l3.5 3.5 3.5-3.5` },
      { to: '/admin/charts', label: 'Top 10 charts', words: 'new hot streaming services', icon: 'M9 20V9h6v11M3 20v-6h6M15 12.5h6V20M2 20h20M12 6V3' },
      { to: '/admin/playlist-import', label: 'Playlist import', words: 'music songs', icon: 'M4 6h12M4 12h8M4 18h6M18 9v8M14.5 14l3.5 3.5 3.5-3.5' },
    ],
  },
  {
    id: 'tv',
    label: 'TV and playback',
    pages: [
      { to: '/admin/livetv', label: 'Live TV', words: 'tuners hdhomerun iptv m3u xmltv guide recording', icon: `${box(3, 8, 18, 12)}M8 3.5l4 4.5 4-4.5` },
      { to: '/admin/channels', label: 'Channels', words: 'tunarr syndicate schedule', icon: `${box(3, 5, 18, 14)}M3 10h18M9 10v9` },
      { to: '/admin/playback', label: 'Playback', words: 'transcode workers subtitles opensubtitles subdl gestdown subsource downloads', icon: `M4 7h9M17 7h3M4 17h3M11 17h9${ring(15, 7, 2)}${ring(9, 17, 2)}` },
    ],
  },
  {
    id: 'people',
    label: 'People',
    pages: [
      { to: '/admin/users', label: 'Users & Invites', words: 'accounts profiles sign-in security password', icon: `${ring(9, 8, 3.5)}M2.5 20c.7-3.6 3.2-5.5 6.5-5.5s5.8 1.9 6.5 5.5M16 4.8a3.5 3.5 0 010 6.4M18 14.8c2 .6 3.2 2.3 3.6 5.2` },
      { to: '/admin/notifications', label: 'Notifications', words: 'discord email webhook', icon: 'M6 16v-5a6 6 0 0112 0v5l1.5 2h-15zM10 21h4' },
    ],
  },
  {
    id: 'connections',
    label: 'Connections',
    pages: [
      { to: '/admin/plex', label: 'Plex account', words: 'friends servers', icon: 'M9 4l7 8-7 8' },
      { to: '/admin/plex-history', label: 'Plex history', words: 'import watched database', icon: `${ring(12, 12, 8.5)}M12 7v5l3 2` },
      { to: '/admin/trakt', label: 'Trakt', words: 'scrobble', icon: `${ring(12, 12, 8.5)}M8 12.5l2.7 2.7L16 9.5` },
      { to: '/admin/youtube', label: 'YouTube', words: 'yt-dlp cookies', icon: `${box(3, 6, 18, 12)}M10.5 9.5l4 2.5-4 2.5z` },
      { to: '/admin/ai', label: 'AI', words: 'model speech recaps posters budget', icon: 'M12 3l2 6.5 6.5 2.5-6.5 2.5-2 6.5-2-6.5L3.5 12 10 9.5z' },
      { to: '/admin/automation', label: 'Automation', words: 'tokens home assistant webhooks events', icon: 'M13 2L4 14h6l-1 8 9-12h-6z' },
    ],
  },
  {
    id: 'server',
    label: 'Server',
    pages: [
      { to: '/admin/health', label: 'Health', badge: 'health', words: 'checks slow failed', icon: 'M3 12h4l2.5-6 4 12 2.5-6h5' },
      { to: '/admin/playback-errors', label: 'Playback errors', words: 'errors bugs source problem grouped channels down unavailable', icon: 'M12 3l9.5 17h-19zM12 10v4.5M12 17.2v.1' },
      { to: '/admin/tasks', label: 'Scheduled Tasks', words: 'jobs indexer run', icon: `${box(4, 5, 16, 15)}M8 3v4M16 3v4M4 10h16` },
      { to: '/admin/logs', label: 'Logs', words: 'errors warnings', icon: `${box(3, 4, 18, 16)}M7 9l3 3-3 3M13 15h4` },
      { to: '/admin/remote', label: 'Remote access', words: 'public address https proxy reachable', icon: `${ring(12, 12, 8.5)}M3.5 12h17M12 3.5c5 5 5 12 0 17M12 3.5c-5 5-5 12 0 17` },
      { to: '/admin/settings', label: 'Settings', words: 'name keys tmdb storage backup restore restart', icon: `${ring(12, 12, 3)}M12 3v2.5M12 18.5V21M3 12h2.5M18.5 12H21M5.6 5.6l1.8 1.8M16.6 16.6l1.8 1.8M18.4 5.6l-1.8 1.8M7.4 16.6l-1.8 1.8` },
      { to: '/admin/server-settings', label: 'Server settings', words: 'tachyon.toml config file transcode parallel read-ahead restart history undo backup security', icon: `${box(4, 4, 16, 16)}M8 9h8M8 12h8M8 15h5` },
      { to: '/admin/about', label: 'About', words: 'version update licence', icon: `${ring(12, 12, 8.5)}M12 11v5.5M12 7.5v.1` },
    ],
  },
];

/** The group that holds the page at this path. */
export function groupOf(pathname: string): NavGroup | undefined {
  const at = pathname.replace(/\/+$/, '');
  return NAV.find((g) => g.pages.some((p) => (p.end ? at === p.to : at === p.to || at.startsWith(`${p.to}/`))));
}
