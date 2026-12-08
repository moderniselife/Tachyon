import { describe, expect, it } from 'vitest';
import { parseHandoff } from './handoff';

describe('parseHandoff', () => {
  const tok = 'MTIzLjQ1Ni43ODk.abcdefghijklmnop';
  it('reads a token and profile from the fragment', () => expect(parseHandoff(`#handoff=${tok}&profile=4`)).toEqual({ token: tok, profile: '4' }));
  it('ignores a bad profile id', () => expect(parseHandoff(`#handoff=${tok}&profile=x"`)).toEqual({ token: tok, profile: null }));
  it('rejects missing or odd tokens', () => {
    expect(parseHandoff('')).toBeNull();
    expect(parseHandoff('#profile=1')).toBeNull();
    expect(parseHandoff('#handoff=short')).toBeNull();
    expect(parseHandoff('#handoff=<script>alert(1)</script>xxxxxxxx')).toBeNull();
  });
});
