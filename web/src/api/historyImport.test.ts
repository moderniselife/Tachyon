import { describe, expect, it } from 'vitest';
import { describeImport, sourceName } from './historyImport';

const r = { source: 'netflix', rows: 900, titles: 240, matched: 212, notFound: 28, inLibrary: 31, markedWatched: 40, at: '' };

describe('describeImport', () => {
  it('says what was found and what is here', () => {
    expect(describeImport(r)).toBe('Found 212 of 240 titles. 31 are on this server; 40 films and episodes marked watched.');
    expect(describeImport({ ...r, titles: 3, matched: 3, notFound: 0, inLibrary: 1, markedWatched: 0 })).toBe('Found 3 titles. 1 is on this server.');
    expect(describeImport({ ...r, inLibrary: 0, markedWatched: 0 })).toBe(
      'Found 212 of 240 titles. None are on this server yet; they shape what Search suggests you request.',
    );
  });
  it('names sources plainly', () => {
    expect(sourceName('netflix')).toBe('Netflix');
    expect(sourceName('csv')).toBe('A CSV file');
  });
});
