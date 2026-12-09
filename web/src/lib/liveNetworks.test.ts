import { describe, expect, it } from 'vitest';
import type { Channel, NetworkSummary, Programme } from '../api/livetv';
import { countsLabel, groupByNetwork, networkColour, pickFeatured } from './liveNetworks';

const NOW = Date.parse('2026-12-09T20:00:00Z');
const prog = (id: string, o: Partial<Programme> = {}): Programme => ({
  id, channelId: '', start: new Date(NOW - 20 * 60_000).toISOString(), stop: new Date(NOW + 40 * 60_000).toISOString(), title: `Show ${id}`, subtitle: null, description: null, episodeNum: null,
  categories: [], icon: null, isNew: false, isPremiere: false, recordingId: null, recordingState: null, ...o,
});
const chan = (id: string, number: string, net: string | null, now: Partial<Programme> | null, o: Partial<Channel> = {}): Channel => ({
  id, tunerId: '1', tunerName: 'T', number, name: `Ch ${id}`, logo: null, hd: false, groupTitle: null, enabled: true, favourite: false,
  network: net ? { id: net, name: net.toUpperCase(), colour: null } : null, now: now ? prog(id, now) : null, next: null, ...o,
});
const net = (id: string, extra: Partial<NetworkSummary> = {}): NetworkSummary => ({ id, name: id, colour: null, logo: null, logoChannelId: null, channelCount: 0, onNowCount: 0, thumbs: [], ...extra });

describe('groupByNetwork', () => {
  it('follows the server order, sorts channels by number and skips empty networks', () => {
    const g = groupByNetwork([chan('a', '72', 'seven', {}), chan('b', '7', 'seven', {}), chan('c', '9', 'nine', {})], [net('nine'), net('abc'), net('seven')]);
    expect(g.map((x) => x.network.id)).toEqual(['nine', 'seven']);
    expect(g[1].channels.map((c) => c.number)).toEqual(['7', '72']);
  });
  it('builds groups for networks the list does not have yet, and for channels with none', () => {
    const g = groupByNetwork([chan('a', '1', 'new', {}), chan('b', '2', null, null), chan('c', '3', 'new', null)], []);
    expect(g.map((x) => [x.network.id, x.network.channelCount, x.network.onNowCount])).toEqual([['new', 2, 1], ['other', 1, 0]]);
  });
});

describe('pickFeatured', () => {
  it('prefers live sport with art, then a movie with art', () => {
    const chans = [chan('1', '1', 'seven', { categories: ['Movie'], icon: 'm.jpg' }), chan('2', '2', 'nine', { categories: ['Sport'], icon: 's.jpg' }), chan('3', '3', 'ten', { categories: ['Sport'] })];
    expect(pickFeatured(chans, NOW)?.channel.id).toBe('2');
    expect(pickFeatured(chans.slice(0, 1).concat(chans[2]), NOW)?.channel.id).toBe('1');
  });
  it('skips a headline that is nearly over when another is under way', () => {
    const late = { categories: ['Sport'], icon: 'a', start: new Date(NOW - 58 * 60_000).toISOString(), stop: new Date(NOW + 2 * 60_000).toISOString() };
    expect(pickFeatured([chan('1', '1', 'a', late), chan('2', '2', 'b', { categories: ['Sport'], icon: 'b' })], NOW)?.channel.id).toBe('2');
  });
  it('falls back to the favourite channel, then to anything on', () => {
    const chans = [chan('1', '1', 'seven', {}), chan('2', '2', 'nine', {}, { favourite: true }), chan('3', '3', 'ten', null)];
    expect(pickFeatured(chans, NOW)?.channel.id).toBe('2');
    expect(pickFeatured(chans, NOW, [])?.programme.title).toBe('Show 2');
    expect(pickFeatured([chan('1', '1', 'seven', {}), chan('3', '3', 'ten', null)], NOW)?.channel.id).toBe('1');
    expect(pickFeatured([chans[2]], NOW)).toBeNull();
  });
  it('ignores a programme that has already finished and counts a favourite network', () => {
    const over = chan('1', '1', 'seven', { start: new Date(NOW - 3600_000).toISOString(), stop: new Date(NOW - 60_000).toISOString() });
    expect(pickFeatured([over], NOW)).toBeNull();
    expect(pickFeatured([chan('1', '1', 'seven', {}), chan('2', '2', 'nine', {})], NOW, ['nine'])?.channel.id).toBe('2');
  });
});

describe('labels', () => {
  it('counts and colours', () => {
    expect(countsLabel({ channelCount: 1, onNowCount: 1 })).toBe('1 channel · 1 on now');
    expect(countsLabel({ channelCount: 5, onNowCount: 4 })).toBe('5 channels · 4 on now');
    expect(networkColour(null)).toBe('var(--accent)');
    expect(networkColour('#d80018')).toBe('#d80018');
  });
});

describe('starredFirst', () => {
  it('moves starred networks to the front and keeps the rest in order', async () => {
    const { starredFirst } = await import('./liveNetworks');
    const g = ['a', 'b', 'c', 'd'].map((id) => ({ network: { id } }));
    expect(starredFirst(g, ['c', 'b']).map((x) => x.network.id)).toEqual(['b', 'c', 'a', 'd']);
    expect(starredFirst(g, []).map((x) => x.network.id)).toEqual(['a', 'b', 'c', 'd']);
  });
});
