import { expect, it } from 'vitest';
import { describe, leaks, type Vpn } from './TorrentVpn';

const on: Vpn = { state: 'connected', from: 'saved', kind: 'wireguard', server: 'vpn.example.org:51820', dns: ['10.64.0.1'], error: null };

it('says what torrents go through', () => {
  expect(describe(on)).toBe('WireGuard through vpn.example.org:51820. Names are only looked up by 10.64.0.1. If it drops, torrents stop.');
  expect(describe({ ...on, state: 'off', kind: null, server: null, dns: [] })).toContain('normal connection');
  expect(describe({ ...on, state: 'failing', error: 'The VPN refused the password' })).toBe('The VPN refused the password.');
});

it('never calls a leak hidden', () => {
  const l = { hidden: true, inside: { address: '198.51.100.7', dnsSeenAs: ['198.51.100.7'] }, outside: { address: '203.0.113.20' } };
  expect(leaks(l)).toBe('Hidden. Torrents are seen as 198.51.100.7, and you as 203.0.113.20. Name lookups come from 198.51.100.7.');
  expect(leaks({ ...l, hidden: false })).toMatch(/^Not hidden/);
});
