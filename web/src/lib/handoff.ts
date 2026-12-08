import { PROFILE_KEY, TOKEN_KEY } from '../api/client';
import { writeStore } from './storage';

export interface Handoff {
  token: string;
  profile: string | null;
}

/** Reads a session handed over by a native app: `#handoff=<token>&profile=<id>`. The token rides in
 *  the fragment, which browsers never send to the server or put in referrers. */
export function parseHandoff(hash: string): Handoff | null {
  const h = new URLSearchParams(hash.replace(/^#/, ''));
  const token = h.get('handoff')?.trim();
  if (!token || !/^[A-Za-z0-9._~+/=-]{16,}$/.test(token)) return null;
  const profile = h.get('profile');
  return { token, profile: profile && /^\d+$/.test(profile) ? profile : null };
}

/** Stores a handed-over session and strips it from the address bar. Returns whether there was one. */
export function consumeHandoff(): boolean {
  const found = parseHandoff(window.location.hash);
  if (!found) return false;
  writeStore(TOKEN_KEY, found.token);
  writeStore(PROFILE_KEY, found.profile);
  // The account details are fetched again for this session.
  writeStore('tachyon.user', null);
  writeStore('tachyon.profiles', null);
  window.history.replaceState(null, '', window.location.pathname + window.location.search);
  return true;
}
