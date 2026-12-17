import { ApiError } from '../api/client';

/** The server said the PIN was wrong (older servers: a 403 saying "wrong PIN"). */
export function isWrongPin(e: unknown): boolean {
  return (
    e instanceof ApiError &&
    e.status === 403 &&
    (e.code === 'wrong_pin' || e.message.trim().toLowerCase() === 'wrong pin')
  );
}

/** What to tell someone whose profile switch failed: "wrong PIN" only when it was, else the server's own words. */
export function profileError(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.code === 'pin_required') return 'This profile needs its PIN.';
    if (isWrongPin(e)) return 'That PIN is not right.';
    if (e.status === 403 && e.message.trim()) return e.message.charAt(0).toUpperCase() + e.message.slice(1);
  }
  return 'Could not switch profile. Try again.';
}
