import { api } from './client';
import type { LoginResponse } from './types';

/** Signing in a TV from a phone (docs/api.md, "Signing in a TV from a phone"). */
export interface PairStart {
  code: string;
  /** Stays on the TV: it is what lets it ask for the answer. */
  secret: string;
  expiresIn: number;
}

export type PairPoll = { status: 'pending' } | { status: 'approved'; login: LoginResponse };

export const startPairing = () => api.post<PairStart>('/auth/pair/start', {});
export const pollPairing = (code: string, secret: string) =>
  api.get<PairPoll>(`/auth/pair/${encodeURIComponent(code)}`, { secret });
/** The phone: who is behind this code? Throws a 404 when it is wrong or ran out. */
export const pairingInfo = (code: string) => api.get<{ valid: boolean; device: string }>(`/auth/pair/${encodeURIComponent(code)}/info`);
export const approvePairing = (code: string) => api.post<{ ok: boolean; device: string }>('/auth/pair', { code });
