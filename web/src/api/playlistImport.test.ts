import { describe, expect, it } from 'vitest';
import { importStatus, isBusy, looksLikePlaylistLink, SYNC_CHOICES } from './playlistImport';
import { parseLimit } from '../admin/playlistImport';

describe('playlist import helpers', () => {
  it('recognises playlist links before sending them', () => {
    expect(looksLikePlaylistLink('https://music.youtube.com/playlist?list=PLabc')).toBe(true);
    expect(looksLikePlaylistLink(' https://www.youtube.com/watch?v=x&list=PLabc ')).toBe(true);
    expect(looksLikePlaylistLink('youtu.be/x?list=PLabc')).toBe(true);
    expect(looksLikePlaylistLink('https://www.youtube.com/watch?v=x')).toBe(false);
    expect(looksLikePlaylistLink('https://example.com/?list=1')).toBe(false);
    expect(looksLikePlaylistLink('')).toBe(false);
  });

  it('says plainly what an import is doing', () => {
    expect(importStatus({ state: 'fetching', error: null })).toBe('Reading the playlist…');
    expect(importStatus({ state: 'failed', error: 'It is private.' })).toBe('It is private.');
    expect(importStatus({ state: 'done', error: null })).toBe('Finished');
    expect(isBusy({ state: 'working' })).toBe(true);
    expect(isBusy({ state: 'done' })).toBe(false);
  });

  it('offers the three sync choices', () => {
    expect(SYNC_CHOICES.map((c) => c.value)).toEqual(['off', 'add', 'mirror']);
  });

  it('reads a limit typed by an admin', () => {
    expect(parseLimit('200', 0, 100000)).toBe(200);
    expect(parseLimit('  0 ', 0, 100000)).toBe(0);
    expect(parseLimit('', 0, 100000)).toBeNull();
    expect(parseLimit('-5', 0, 100000)).toBeUndefined();
    expect(parseLimit('1.5', 0, 100000)).toBeUndefined();
    expect(parseLimit('100001', 0, 100000)).toBeUndefined();
    expect(parseLimit('0', 1, 10)).toBeUndefined();
  });
});
