import { describe, expect, it } from 'vitest';
import { joinLink } from './inviteLink';

describe('joinLink', () => {
  it('keeps the server address after the hash, as the server builds it', () => {
    const link = joinLink('https://tv.example.com:8443/', 'ABCD2345', 'Home & Co', 'https://join.example.com/join');
    expect(link).toBe('https://join.example.com/join#s=https%3A%2F%2Ftv%2Eexample%2Ecom%3A8443&c=ABCD2345&n=Home%20%26%20Co');
    expect(link.split('#')[0]).not.toContain('tv.example.com');
  });
  it('leaves the name out when there is none', () => {
    expect(joinLink('http://10.0.0.2:8790', 'ABCD2345', '', 'https://j/join')).toBe('https://j/join#s=http%3A%2F%2F10%2E0%2E0%2E2%3A8790&c=ABCD2345');
  });
});
