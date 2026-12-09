import { describe, expect, it } from 'vitest';
import { ago } from './LiveTv';
import { addSummary, deviceDetail, deviceTitle, rateText, scanText, signalTone, type DiscoveredDevice } from './LiveTvDevices';

describe('ago', () => {
  const now = Date.parse('2026-12-09T10:00:00Z');
  it('describes refresh times', () => {
    expect(ago(null, now)).toBe('never');
    expect(ago('2026-12-09T09:59:30Z', now)).toBe('just now');
    expect(ago('2026-12-09T09:50:00Z', now)).toBe('10 min ago');
    expect(ago('2026-12-09T07:00:00Z', now)).toBe('3 h ago');
    expect(ago('2026-12-06T10:00:00Z', now)).toBe('3 d ago');
  });
});

describe('tuner devices', () => {
  const dev: DiscoveredDevice = { deviceId: '1080ABCD', baseUrl: 'http://192.168.1.50', lineupUrl: 'http://192.168.1.50/lineup.json', tunerCount: 4, model: 'HDFX-4K', firmware: '20240101', name: null, foundBy: 'udp', added: false };
  it('names and describes a found device', () => {
    expect(deviceTitle(dev)).toBe('HDHomeRun HDFX-4K 1080ABCD');
    expect(deviceTitle({ ...dev, name: ' Lounge ' })).toBe('Lounge');
    expect(deviceDetail(dev)).toBe('HDFX-4K · 4 tuners · firmware 20240101');
    expect(deviceDetail({ ...dev, tunerCount: 1, model: null, firmware: null })).toBe('1 tuner');
  });
  it('colours signal readings', () => {
    expect(signalTone(95)).toBe('ok');
    expect(signalTone(55)).toBe('warn');
    expect(signalTone(10)).toBe('bad');
    expect(signalTone(null)).toBe('muted');
  });
  it('writes scan progress and rates', () => {
    expect(scanText({ scanning: true, progress: 42, found: 7, source: 'Antenna', sources: [] })).toBe('Scanning antenna… 42%, 7 found so far');
    expect(scanText({ scanning: false, progress: null, found: 1, source: null, sources: [] })).toBe('Scan finished: 1 channel found.');
    expect(scanText({ scanning: false, progress: null, found: null, source: null, sources: [] })).toBe('No scan running.');
    expect(rateText(19_392_000)).toBe('19.4 Mbit/s');
    expect(rateText(640_000)).toBe('640 kbit/s');
    expect(rateText(null)).toBe('');
  });
});

describe('addSummary', () => {
  it('counts what was added', () => {
    expect(addSummary([{ name: 'Sydney', tunerId: '1', error: null }, { name: 'Perth', tunerId: null, error: 'x' }])).toBe('1 added, 1 failed');
    expect(addSummary([])).toBe('Nothing added');
  });
});
