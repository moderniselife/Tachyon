import { describe, expect, it } from 'vitest';
import type { Version } from '../api/types';
import { defaultVersion, editionName, editionsOf, failoverVersion, groupByEdition, versionText } from './versions';

const v = (fileId: string, label: string, edition: string | null, preferred = false): Version => ({
  fileId, label, edition, source: 'remux', storage: 's', size: 58_200_000_000, score: 900, resolution: 2160, hdr: 'hdr10', videoCodec: 'hevc', audioChannels: 8, atmos: true, bitrateKbps: 60000, preferred,
});

describe('versions', () => {
  const list = [v('1', '4K HDR10 · Remux · Atmos', null), v('2', "Director's Cut · 1080p · WEB-DL", "Director's Cut", true), v('3', '1080p · WEB-DL', null)];
  it('shows label and size', () => {
    expect(versionText(list[0])).toBe('4K HDR10 · Remux · Atmos · 58.2 GB');
  });
  it('defaults to the preferred version, else the first', () => {
    expect(defaultVersion(list)?.fileId).toBe('2');
    expect(defaultVersion([v('9', 'x', null)])?.fileId).toBe('9');
    expect(defaultVersion(undefined)).toBeUndefined();
  });
  it('groups by edition in order of appearance', () => {
    expect(editionsOf(list)).toEqual([null, "Director's Cut"]);
    expect(groupByEdition(list).map((g) => g.versions.map((x) => x.fileId))).toEqual([['1', '3'], ['2']]);
    expect(editionName(null)).toBe('Standard');
  });
});

describe('failoverVersion', () => {
  const list = [v('a', 'A', null), v('b', 'B', "Director's Cut"), v('c', 'C', null), v('d', 'D', null)];
  it('picks the best untried copy of the same edition', () => {
    expect(failoverVersion(list, 'a', new Set())?.fileId).toBe('c');
    expect(failoverVersion(list, 'c', new Set(['a']))?.fileId).toBe('d');
  });
  it('falls back to another edition, then gives up', () => {
    expect(failoverVersion(list, 'd', new Set(['a', 'c']))?.fileId).toBe('b');
    expect(failoverVersion(list, 'b', new Set(['a', 'c', 'd']))).toBeUndefined();
    expect(failoverVersion([v('a', 'A', null)], 'a', new Set())).toBeUndefined();
  });
});
