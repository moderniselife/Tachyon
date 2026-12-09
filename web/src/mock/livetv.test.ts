import { describe, expect, it } from 'vitest';
import { handleLiveTv, MOCK_PROGRAMME_COUNT } from './livetv';
import { layoutRow, visibleCells } from '../lib/guide';
import type { Guide } from '../api/livetv';

describe('mock live TV', () => {
  it('has thousands of programmes and a guide that lays out fast', () => {
    expect(MOCK_PROGRAMME_COUNT).toBeGreaterThan(2000);
    const start = Date.now() - 3600_000;
    const end = start + 24 * 3600_000;
    const r = handleLiveTv('GET', '/livetv/guide', new URLSearchParams({ start: new Date(start).toISOString(), end: new Date(end).toISOString() }), undefined)!;
    const g = r.body as Guide;
    expect(g.channels.length).toBe(36);
    const t0 = performance.now();
    let n = 0;
    for (const c of g.channels) n += visibleCells(layoutRow(c.programmes, start, end), 0, 1400).length;
    expect(performance.now() - t0).toBeLessThan(200);
    expect(n).toBeGreaterThan(36);
  });

  it('schedules and cancels a recording', () => {
    const g = handleLiveTv('GET', '/livetv/guide', new URLSearchParams({ channelIds: '1' }), undefined)!.body as Guide;
    const p = g.channels[0].programmes.find((x) => !x.recordingState)!;
    const r = handleLiveTv('POST', '/livetv/recordings', new URLSearchParams(), { programmeId: p.id })!;
    expect(r.status).toBe(201);
    expect(handleLiveTv('DELETE', `/livetv/recordings/${(r.body as { id: string }).id}`, new URLSearchParams(), undefined)!.status).toBe(204);
  });
});

describe('mock networks', () => {
  it('lists the networks in order with counts, and one with its channels', () => {
    const list = handleLiveTv('GET', '/livetv/networks', new URLSearchParams(), undefined)!.body as { items: { id: string; channelCount: number; onNowCount: number }[] };
    expect(list.items.map((n) => n.id)).toEqual(['seven', 'nine', 'ten', 'abc', 'sbs', 'your-channels']);
    expect(list.items.reduce((a, n) => a + n.channelCount, 0)).toBe(36);
    const seven = handleLiveTv('GET', '/livetv/networks/seven', new URLSearchParams(), undefined)!.body as { channels: { name: string; network: { id: string } }[] };
    expect(seven.channels.map((c) => c.name)).toEqual(['7', '7two', '7mate', '7flix']);
    expect(handleLiveTv('GET', '/livetv/networks/nope', new URLSearchParams(), undefined)!.status).toBe(404);
  });
});
