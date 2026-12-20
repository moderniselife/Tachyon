import { describe, expect, it } from 'vitest';
import { isPairCode, normaliseCode, pairLink, parsePairInput, relayTvLink, sameServer } from './pairLink';

describe('pair links', () => {
  it('reads a typed code loosely', () => {
    expect(normaliseCode(' ab2-c3d ')).toBe('AB2C3D');
    expect(parsePairInput('ab2 c3d')).toEqual({ code: 'AB2C3D', server: null });
    expect(isPairCode('AB2C3')).toBe(false);
    // 0, O, 1, I and L are never in a code
    expect(isPairCode('AB0C3D')).toBe(false);
  });

  it('round trips the QR code the TV shows', () => {
    const link = pairLink('http://192.168.1.20:8790', 'AB2C3D');
    expect(link).toBe('tachyon://pair?s=http%3A%2F%2F192.168.1.20%3A8790&c=AB2C3D');
    expect(parsePairInput(link)).toEqual({ code: 'AB2C3D', server: 'http://192.168.1.20:8790' });
  });

  it('reads the web form of the link and nothing else', () => {
    expect(parsePairInput('https://tachyon.example.com/pair?c=AB2C3D')).toEqual({ code: 'AB2C3D', server: 'https://tachyon.example.com' });
    for (const bad of ['', 'hello world', 'https://example.com/other?c=AB2C3D', 'tachyon://join?c=AB2C3D', 'tachyon://pair?c=nope', 'javascript:alert(1)']) {
      expect(parsePairInput(bad)).toBeNull();
    }
    // a server that is not http(s) is dropped, not trusted
    expect(parsePairInput('tachyon://pair?s=javascript%3Aalert(1)&c=AB2C3D')).toEqual({ code: 'AB2C3D', server: null });
  });

  it('knows whether a link is for this server', () => {
    expect(sameServer({ code: 'AB2C3D', server: null }, 'http://a:1')).toBe(true);
    expect(sameServer({ code: 'AB2C3D', server: 'http://a:1' }, 'http://a:1/')).toBe(true);
    expect(sameServer({ code: 'AB2C3D', server: 'http://b:1' }, 'http://a:1')).toBe(false);
  });
});

describe('relayTvLink', () => {
  it('puts the code after the # so no server is sent it', () => {
    expect(relayTvLink('https://relay.example.org/', 'ab2-c3d')).toBe('https://relay.example.org/tv#c=AB2C3D');
  });
});
