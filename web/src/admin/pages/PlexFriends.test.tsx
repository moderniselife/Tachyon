import { describe, expect, it } from 'vitest';
import { serverStatus, type PlexServer } from './PlexFriends';

const base: PlexServer = { machineId: 'm', name: 'Sam', owner: 'sam', owned: false, enabled: true, online: null, latencyMs: null, error: null, itemsImported: 0, importError: null, importing: false, activeStreams: 0, libraries: [] };

describe('serverStatus', () => {
  it('reports online with latency, offline with the reason, and unchecked', () => {
    expect(serverStatus({ ...base, online: true, latencyMs: 42 })).toEqual({ tone: 'ok', text: 'Online · 42 ms' });
    expect(serverStatus({ ...base, online: false, error: 'timed out' })).toEqual({ tone: 'bad', text: 'Offline · timed out' });
    expect(serverStatus(base).tone).toBe('muted');
  });
});
