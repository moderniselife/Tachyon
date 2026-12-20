import { describe, expect, it } from 'vitest';
import { parseHostEvent } from './hostBridge';
import { previousRunReport } from './hostCrash';

describe('the host note about an app that ended while playing', () => {
  it('is read from the host and ignored when empty', () => {
    expect(parseHostEvent({ tachyon: 'v1', type: 'previousRun', text: 'player: playing /x.mkv' })).toEqual({ type: 'previousRun', text: 'player: playing /x.mkv' });
    expect(parseHostEvent({ tachyon: 'v1', type: 'previousRun', text: '' })).toBeNull();
  });

  it('becomes a crash report the server logs', () => {
    const r = previousRunReport('player: playing /a.mkv hls=false', 'xbox', '1.0');
    expect(r.app).toBe('xbox');
    expect(r.error).toContain('ended while playing');
    expect(r.details).toContain('/a.mkv');
  });
});
