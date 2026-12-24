import { describe, expect, it } from 'vitest';
import { titleLink } from './titleLink';

describe('titleLink', () => {
  it('joins the server address and the page route', () => {
    expect(titleLink('title', 'abc', 'https://tv.example.com/')).toBe('https://tv.example.com/title/abc?from=share');
    expect(titleLink('album', '7', 'http://10.0.0.2:8790')).toBe('http://10.0.0.2:8790/album/7?from=share');
    expect(titleLink('book', '7', 'https://x')).toBe('https://x/book/7?from=share');
  });
  it('uses the listen page for audiobooks and escapes the id', () => {
    expect(titleLink('audiobook', 'a b', 'https://x')).toBe('https://x/listen/a%20b?from=share');
  });
});
