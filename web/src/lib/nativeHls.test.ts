import { describe, expect, it } from 'vitest';
import { preferNativeHls } from './nativeHls';

const yes = () => 'maybe';
const no = () => '';

describe('preferNativeHls', () => {
  it('Chrome that says it plays HLS still gets hls.js', () => {
    const chrome = { userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36', vendor: 'Google Inc.', mediaSource: true };
    expect(preferNativeHls(yes, chrome)).toBe(false);
  });
  it('Safari plays it itself', () => {
    const safari = { userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Safari/605.1.15', vendor: 'Apple Computer, Inc.', mediaSource: true };
    expect(preferNativeHls(yes, safari)).toBe(true);
  });
  it('an iPhone without Media Source can only play it itself', () => {
    expect(preferNativeHls(yes, { userAgent: 'iPhone', vendor: 'Apple Computer, Inc.', mediaSource: false })).toBe(true);
  });
  it('a browser that cannot play HLS gets hls.js', () => {
    expect(preferNativeHls(no, { userAgent: 'Firefox', vendor: '', mediaSource: true })).toBe(false);
  });
});
