import { describe, expect, it } from 'vitest';
import { ApiError } from '../api/client';
import { profileError } from './profileError';

describe('profileError', () => {
  it('says the PIN was wrong only when it was', () => {
    expect(profileError(new ApiError(403, 'wrong_pin', 'wrong PIN'))).toBe('That PIN is not right.');
    expect(profileError(new ApiError(403, 'forbidden', 'wrong PIN'))).toBe('That PIN is not right.');
  });
  it('shows the server message for any other refusal', () => {
    expect(profileError(new ApiError(403, 'forbidden', 'this account is look-only'))).toBe('This account is look-only');
  });
  it('asks for the PIN when it is required', () => {
    expect(profileError(new ApiError(403, 'pin_required', 'this profile needs its PIN'))).toBe('This profile needs its PIN.');
  });
  it('falls back for other failures', () => {
    expect(profileError(new Error('x'))).toBe('Could not switch profile. Try again.');
  });
});
