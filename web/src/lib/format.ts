import type { Badge, EpisodeCard, TitleCard } from '../api/types';

const pad = (n: number) => (n < 10 ? `0${n}` : String(n));

/** 6:02, 1:02:09 */
export function fmtClock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

/** −17:58 */
export function fmtRemaining(ms: number): string {
  return `−${fmtClock(ms)}`;
}

/** "22 min", "1h 52m", "2h" */
export function fmtDuration(ms: number | null | undefined): string {
  if (!ms || ms <= 0) return '';
  const mins = Math.round(ms / 60000);
  if (mins < 60) return `${Math.max(1, mins)} min`;
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return m ? `${h}h ${m}m` : `${h}h`;
}

/** "14 min left", "under a minute left" */
export function fmtLeft(durationMs: number | null | undefined, positionMs: number | null | undefined): string {
  if (!durationMs || positionMs == null) return '';
  const left = durationMs - positionMs;
  if (left <= 0) return '';
  if (left < 60000) return 'under a minute left';
  return `${Math.round(left / 60000)} min left`;
}

/** 0.14 s */
export function fmtSeconds(ms: number, digits = 2): string {
  return `${(ms / 1000).toFixed(digits)} s`;
}

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB', 'EB'];
/** 2.31 PB (decimal units, as storage vendors and the design use) */
export function fmtBytes(bytes: number, digits = 2): string {
  if (!isFinite(bytes) || bytes <= 0) return '0 B';
  let i = 0;
  let v = bytes;
  while (v >= 1000 && i < UNITS.length - 1) {
    v /= 1000;
    i++;
  }
  return `${i === 0 ? v.toFixed(0) : v.toFixed(digits)} ${UNITS[i]}`;
}

export function fmtBitrate(kbps: number | null | undefined): string {
  if (!kbps) return '';
  return kbps >= 1000 ? `${(kbps / 1000).toFixed(1)} Mbps` : `${Math.round(kbps)} kbps`;
}

export function fmtResolution(width: number | null, height: number | null): string {
  const h = height ?? 0;
  const w = width ?? 0;
  if (h >= 2000 || w >= 3600) return '4K';
  if (h >= 1000 || w >= 1800) return '1080p';
  if (h >= 700 || w >= 1200) return '720p';
  if (h > 0) return `${h}p`;
  return '';
}

export function fmtCodec(codec: string): string {
  const c = codec.toLowerCase();
  if (c === 'hevc' || c === 'h265') return 'HEVC';
  if (c === 'h264' || c === 'avc') return 'H.264';
  if (c === 'av1') return 'AV1';
  if (c === 'vp9') return 'VP9';
  return codec.toUpperCase();
}

export const BADGE_LABEL: Record<Exclude<Badge, null>, string> = {
  'binge-ready': 'Binge ready',
  'new-episode': 'New episode',
  'new-series': 'New series',
  returning: 'Returning',
  ended: 'Ended',
};

export function badgeLabel(b: Badge): string | null {
  return b ? BADGE_LABEL[b] : null;
}

/** Number out of a season card title ("Season 2", "Specials" -> null). */
export function seasonNumberOf(card: TitleCard, index: number): number {
  if (typeof card.number === 'number') return card.number;
  const m = /(\d+)/.exec(card.title);
  return m ? Number(m[1]) : index + 1;
}

export function yearRange(first: string | null, last: string | null, year: number | null): string {
  const a = first ? new Date(first).getUTCFullYear() : year;
  const b = last ? new Date(last).getUTCFullYear() : null;
  if (!a) return '';
  if (b && b !== a) return `${a}–${b}`;
  return String(a);
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;
}

export function isEpisodeCard(t: TitleCard): t is EpisodeCard {
  return t.kind === 'episode';
}

export function clockTime(d: Date): string {
  let h = d.getHours();
  const ap = h >= 12 ? 'pm' : 'am';
  h = h % 12 || 12;
  return `${h}:${pad(d.getMinutes())} ${ap}`;
}
