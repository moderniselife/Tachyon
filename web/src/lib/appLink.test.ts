import { describe, expect, it } from 'vitest';
import { appLink, canOpenInApp } from './appLink';

describe('appLink', () => {
  it('builds the links the apps handle', () => {
    expect(appLink('party', 'ABC234')).toBe('tachyon://party/ABC234');
    expect(appLink('live', 'ch 1')).toBe('tachyon://live/ch%201');
  });
  it('offers the button where there is an app to open', () => {
    expect(canOpenInApp('Mozilla/5.0 (Linux; Android 14; SM-S921B) AppleWebKit/537.36 Chrome/126 Mobile Safari/537.36', 5)).toBe(true);
    expect(canOpenInApp('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 Safari/604.1', 5)).toBe(true);
    // an iPad asking for the desktop site
    expect(canOpenInApp('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/17.0 Safari/605.1.15', 5)).toBe(true);
    expect(canOpenInApp('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/126 Safari/537.36', 0)).toBe(false);
    expect(canOpenInApp('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/126 Safari/537.36', 0)).toBe(false);
  });
});
