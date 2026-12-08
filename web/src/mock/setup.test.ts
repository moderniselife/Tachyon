import { describe, expect, it } from 'vitest';
import { handleAdmin, mockHealth } from './admin';

const call = (method: string, path: string, body?: unknown) => handleAdmin(method, path, new URLSearchParams(), body)!;

describe('mock setup and remote routes', () => {
  it('walks the wizard: test, add, restart needed, remove', () => {
    const bad = call('POST', '/admin/sources/test', { kind: 'local', root: '/missing/folder' });
    expect((bad.body as { ok: boolean }).ok).toBe(false);
    expect(call('POST', '/admin/sources/test', { kind: 'local', root: 'relative' }).status).toBe(400);
    expect((call('POST', '/admin/sources/test', { kind: 'http', baseUrl: 'https://dav.example.com/x' }).body as { ok: boolean }).ok).toBe(true);

    const added = call('POST', '/admin/sources', { name: 'wizard-nas', kind: 'local', root: '/mnt/wizard' });
    expect(added.status).toBe(201);
    expect(call('POST', '/admin/sources', { name: 'wizard-nas', kind: 'local', root: '/mnt/wizard' }).status).toBe(409);
    const st = call('GET', '/admin/setup').body as { sources: string[]; addedInWebApp: string[]; restartRequired: boolean; canRestart: boolean };
    expect(st.sources).toContain('wizard-nas');
    expect(st.addedInWebApp).toEqual(['wizard-nas']);
    expect(st.restartRequired).toBe(true);
    expect(call('GET', '/admin/libraries').body).toMatchObject({ sources: expect.arrayContaining(['wizard-nas']) });

    expect(call('DELETE', '/admin/sources/seedbox-a').status).toBe(404);
    expect(call('DELETE', '/admin/sources/wizard-nas').status).toBe(204);
    expect((call('GET', '/admin/setup').body as { addedInWebApp: string[] }).addedInWebApp).toEqual([]);
  });

  it('creates the library kinds the wizard offers', () => {
    for (const kind of ['music', 'photos', 'books']) {
      const r = call('POST', '/admin/libraries', { name: `W ${kind}`, kind, rules: [{ sources: ['nas-local'], pathPrefixes: [], excludePrefixes: [], all: false }] });
      expect(r.status).toBe(200);
    }
  });

  it('checks a TMDB key', () => {
    expect(call('POST', '/admin/setup/tmdb', { apiKey: 'has space' }).status).toBe(400);
    expect(call('POST', '/admin/setup/tmdb', { apiKey: '0000rejected' }).status).toBe(400);
    expect(call('POST', '/admin/setup/tmdb', { apiKey: '0123456789abcdef0123456789abcdef' }).body).toMatchObject({ configured: true });
    expect(call('POST', '/admin/setup/tmdb', { apiKey: '' }).body).toMatchObject({ configured: false });
  });

  it('runs the reachability handshake', () => {
    expect(call('POST', '/admin/remote/nonce', {}).status).toBe(400); // no public URL yet
    const n = call('POST', '/admin/remote/nonce', { publicUrl: 'https://tv.example.org' }).body as { nonce: string; url: string };
    expect(n.url).toContain(n.nonce);
    expect((call('POST', '/admin/remote/check', { nonce: n.nonce, ok: true }).body as { reachable: boolean }).reachable).toBe(false); // nothing arrived yet
    expect(mockHealth('forged').nonce).toBeNull();
    expect(mockHealth(n.nonce).nonce).toBe(n.nonce);
    expect(call('POST', '/admin/remote/check', { nonce: n.nonce, ok: true }).body).toMatchObject({ reachable: true, arrived: true });
    expect(call('POST', '/admin/remote/check', { nonce: n.nonce, ok: false, error: 'Failed to fetch' }).body).toMatchObject({ reachable: false, arrived: true });
  });

  it('describes remote access with proxy snippets for each tool', () => {
    const r = call('GET', '/admin/remote').body as { lanUrls: string[]; snippets: Record<string, string>; trustedProxies: string[]; healthPath: string };
    expect(r.lanUrls.length).toBeGreaterThan(0);
    expect(Object.keys(r.snippets).sort()).toEqual(['caddy', 'nginx', 'tailscale', 'traefik']);
    expect(r.snippets.nginx).toContain('Upgrade');
    expect(r.healthPath).toBe('/api/v1/health');
  });

  it('reports an update with the upgrade command', () => {
    const u = call('GET', '/admin/update').body as { updateAvailable: boolean; latest: string; install: { command: string } };
    expect(u.updateAvailable).toBe(true);
    expect(u.latest).toBe('0.9.0');
    expect(u.install.command).toMatch(/docker compose pull/);
  });
});
