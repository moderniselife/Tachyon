import { describe, expect, it } from 'vitest';
import { ago } from './LiveTv';
import { addSummary, holdsNote, pickable, playlistLines, deviceDetail, deviceTitle, rateText, scanText, signalTone, type DiscoveredDevice } from './LiveTvDevices';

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
    expect(addSummary([{ name: 'Sydney', tunerId: '1', error: null }, { name: 'Foxtel', tunerId: null, error: 'no channels to play' }])).toBe(
      '1 added, 1 not added (Foxtel: no channels to play)',
    );
    expect(addSummary([])).toBe('Nothing added');
  });
});

describe('what an i.mjh.nz folder holds', () => {
  it('only folders with channels can be picked', () => {
    expect(pickable({ name: 'Sydney', url: 'u', holds: 'channels' })).toBe(true);
    expect(pickable({ name: 'PlutoTV', url: 'u', holds: 'guide' })).toBe(false);
    expect(pickable({ name: 'Foxtel', url: 'u', holds: 'addon' })).toBe(false);
    expect(pickable({ name: 'au', url: 'u', holds: 'folders' })).toBe(false);
    // an older server says nothing: as before, anything may be picked
    expect(pickable({ name: 'x', url: 'u' })).toBe(true);
  });
  it('says why the others are not', () => {
    expect(holdsNote('guide')).toMatch(/guide only/i);
    expect(holdsNote('addon')).toMatch(/Kodi add-on/);
    expect(holdsNote('channels')).toBeNull();
    expect(holdsNote('folders')).toBeNull();
  });
});

describe('playlistLines', () => {
  it('counts lines with a link, not notes or blanks', () => {
    expect(playlistLines('')).toBe(0);
    expect(playlistLines('https://h/a.m3u\n\n# note https://x\nKids: https://h/k.m3u https://h/k.xml\nno link')).toBe(2);
  });
});
