import { api } from './client';
import type { LoginResponse } from './types';

/** Email on an account and signing in by email (docs/api.md, "Email sign-in"). */
export interface MyEmail {
  /** The confirmed address, if any. */
  email: string | null;
  confirmed: boolean;
  /** An address whose confirmation link was sent and has not been opened yet. */
  pending: string | null;
  /** Whether the server lets people sign in with a link sent to a confirmed address. */
  signInEnabled: boolean;
}

export const getMyEmail = () => api.get<MyEmail>('/me/email');
export const setMyEmail = (email: string) => api.put<MyEmail>('/me/email', { email });
export const clearMyEmail = () => api.del<void>('/me/email');
/** Public: does this server offer "Email me a sign-in link"? */
export const emailStatus = () => api.get<{ enabled: boolean; relayUrl?: string | null }>('/auth/email').then((r) => r, () => ({ enabled: false, relayUrl: null }));
export const emailSignInOn = () => emailStatus().then((r) => r.enabled);
/** Public: always the same answer, whether or not the address has an account. */
export const requestEmailLink = (email: string, pairCode?: string | null) =>
  api.post<{ ok: boolean; message: string }>('/auth/email/link', pairCode ? { email, pairCode } : { email });
export const confirmEmail = (token: string) => api.post<{ ok: boolean }>('/auth/email/confirm', { token });
export const redeemEmailLink = (token: string, code?: string) => api.post<LoginResponse>('/auth/email/redeem', code ? { token, code } : { token });
