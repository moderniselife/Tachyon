/** Grouping and picking for the Live TV "Networks" view. Pure, so it is easy to test. */
import type { Channel, NetworkSummary, Programme } from '../api/livetv';
import { progressAt } from './guide';

export interface NetworkGroup {
  network: NetworkSummary;
  channels: Channel[];
}

const numberKey = (c: Channel): number => {
  const n = parseFloat(c.number.replace('-', '.'));
  return Number.isFinite(n) ? n : Number.MAX_SAFE_INTEGER;
};

/** What a channel is airing at `nowMs` (the guide's "now" can lag a refresh behind). */
export function airing(c: Channel, nowMs: number): Programme | null {
  const p = c.now;
  return p && Date.parse(p.start) <= nowMs && Date.parse(p.stop) > nowMs ? p : null;
}

/** Channels under their network, in the order of `networks` (the server's order). A channel whose
 *  network the list does not have yet gets a group built from the channel itself, after the rest. */
export function groupByNetwork(channels: Channel[], networks: NetworkSummary[] = []): NetworkGroup[] {
  const by = new Map<string, Channel[]>();
  const extra = new Map<string, NetworkSummary>();
  const known = new Set(networks.map((n) => n.id));
  for (const c of channels) {
    const id = c.network?.id ?? 'other';
    if (!known.has(id) && !extra.has(id)) {
      extra.set(id, { id, name: c.network?.name ?? 'Other', colour: c.network?.colour ?? null, logo: c.logo, logoChannelId: c.logo ? c.id : null, channelCount: 0, onNowCount: 0, thumbs: [] });
    }
    by.set(id, [...(by.get(id) ?? []), c]);
  }
  const out: NetworkGroup[] = [];
  for (const n of [...networks, ...extra.values()]) {
    const list = by.get(n.id);
    if (!list?.length) continue;
    const sorted = [...list].sort((a, b) => numberKey(a) - numberKey(b));
    out.push({ network: extra.has(n.id) ? { ...n, channelCount: list.length, onNowCount: list.filter((c) => c.now).length } : n, channels: sorted });
  }
  return out;
}

export interface Featured {
  channel: Channel;
  programme: Programme;
}

const isSport = (p: Programme) => p.categories.some((c) => /sport/i.test(c));
const isMovie = (p: Programme) => p.categories.some((c) => /movie|film/i.test(c));

/** The airing for the billboard: live sport or a movie that has art (one that is well under way but
 *  not nearly over first), else what the favourite channel is showing, else anything with art, else
 *  anything on. */
export function pickFeatured(channels: Channel[], nowMs: number, favouriteNetworks: string[] = []): Featured | null {
  const live = channels.flatMap((channel) => {
    const programme = airing(channel, nowMs);
    return programme ? [{ channel, programme }] : [];
  });
  const art = (f: Featured) => !!f.programme.icon;
  const sweet = (f: Featured) => {
    const x = progressAt(f.programme, nowMs);
    return x >= 0.1 && x <= 0.85 ? 0 : 1;
  };
  const byStable = (list: Featured[], key: (f: Featured) => number) => [...list].sort((a, b) => key(a) - key(b))[0] ?? null;
  const headline = live.filter((f) => art(f) && (isSport(f.programme) || isMovie(f.programme)));
  // Sport before films; each in channel order unless one is nearly over.
  const pick = byStable(headline, (f) => sweet(f) * 2 + (isSport(f.programme) ? 0 : 1));
  if (pick) return pick;
  const fav = live.filter((f) => f.channel.favourite || (f.channel.network && favouriteNetworks.includes(f.channel.network.id)));
  return byStable(fav, (f) => (art(f) ? 0 : 1)) ?? byStable(live, (f) => (art(f) ? 0 : 1));
}

/** The network colour, or the viewer's accent when it has none. */
export const networkColour = (colour: string | null | undefined): string => colour ?? 'var(--accent)';

/** `colour` at `pct` percent over transparent (works for hex and for the accent variable). */
export const tint = (colour: string | null | undefined, pct: number): string => `color-mix(in srgb, ${networkColour(colour)} ${pct}%, transparent)`;

/** "5 channels · 4 on now" */
export function countsLabel(n: Pick<NetworkSummary, 'channelCount' | 'onNowCount'>): string {
  return `${n.channelCount} ${n.channelCount === 1 ? 'channel' : 'channels'} · ${n.onNowCount} on now`;
}

/** Starred networks first; otherwise the order is kept. */
export function starredFirst<T extends { network: { id: string } }>(groups: T[], starred: string[]): T[] {
  return [...groups].sort((a, b) => Number(starred.includes(b.network.id)) - Number(starred.includes(a.network.id)));
}
