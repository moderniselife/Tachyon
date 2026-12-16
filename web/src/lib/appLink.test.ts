import { describe, expect, it } from 'vitest';
import { appLink, canOpenInApp, inviteAppLink } from './appLink';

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

describe('inviteAppLink', () => {
  const android = 'Mozilla/5.0 (Linux; Android 14; SM-S921B) AppleWebKit/537.36 Chrome/126 Mobile Safari/537.36';
  const iphone = 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 Safari/604.1';
  const desktop = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/126 Safari/537.36';
  it('opens an invite in the app on phones', () => {
    expect(inviteAppLink('https://tv.example/party/abc234', iphone, 5)).toBe('tachyon://party/ABC234');
    expect(inviteAppLink('https://tv.example/party/ABC234', android, 5)).toBe(
      'intent://party/ABC234#Intent;scheme=tachyon;package=dev.tachyon.android;S.browser_fallback_url=https%3A%2F%2Ftv.example%2Fparty%2FABC234;end',
    );
  });
  it('leaves everything else on the web', () => {
    expect(inviteAppLink('https://tv.example/party/ABC234', desktop, 0)).toBeNull();
    expect(inviteAppLink('https://tv.example/party', iphone, 5)).toBeNull();
    expect(inviteAppLink('https://tv.example/title/12', iphone, 5)).toBeNull();
  });
});
