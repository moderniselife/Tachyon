import { describe, expect, it } from 'vitest';
import { androidAppLink, canOpenInAndroidApp } from './appLink';

describe('appLink', () => {
  it('builds the links the Android app handles', () => {
    expect(androidAppLink('party', 'ABC234')).toBe('tachyon://party/ABC234');
    expect(androidAppLink('live', 'ch 1')).toBe('tachyon://live/ch%201');
  });
  it('offers the button on Android browsers only', () => {
    expect(canOpenInAndroidApp('Mozilla/5.0 (Linux; Android 14; SM-S921B) AppleWebKit/537.36 Chrome/126 Mobile Safari/537.36')).toBe(true);
    expect(canOpenInAndroidApp('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 Safari/604.1')).toBe(false);
    expect(canOpenInAndroidApp('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/126 Safari/537.36')).toBe(false);
  });
});
