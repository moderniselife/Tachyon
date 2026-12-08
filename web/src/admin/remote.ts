// Pure helpers for the Remote access page.
import type { RemoteNonce } from './types';

export interface BrowserProbe {
  ok: boolean;
  status?: number;
  error?: string;
  latencyMs: number;
}

/**
 * Fetch the server-issued reachability URL from this browser and check the nonce comes back.
 * `fetchImpl` is injectable for tests. The server separately records that the request arrived.
 */
export async function probePublicUrl(n: Pick<RemoteNonce, 'url' | 'nonce'>, fetchImpl: typeof fetch = fetch, timeoutMs = 8000): Promise<BrowserProbe> {
  const t0 = Date.now();
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const res = await fetchImpl(n.url, { cache: 'no-store', signal: ctl.signal, credentials: 'omit' });
    const latencyMs = Date.now() - t0;
    if (!res.ok) return { ok: false, status: res.status, error: `answered ${res.status}`, latencyMs };
    const body = (await res.json().catch(() => null)) as { ok?: boolean; nonce?: string | null } | null;
    if (!body || body.ok !== true) return { ok: false, status: res.status, error: 'the answer was not from Tachyon', latencyMs };
    if (body.nonce !== n.nonce) return { ok: false, status: res.status, error: 'the answer did not carry the nonce (another server, or a cached page)', latencyMs };
    return { ok: true, status: res.status, latencyMs };
  } catch (e) {
    const aborted = e instanceof DOMException && e.name === 'AbortError';
    return { ok: false, error: aborted ? `no answer within ${Math.round(timeoutMs / 1000)} s` : e instanceof Error ? e.message : 'request failed', latencyMs: Date.now() - t0 };
  } finally {
    clearTimeout(timer);
  }
}

/** 0 = off, otherwise "4 Mbps" or "800 kbps". */
export function fmtCap(kbps: number): string {
  if (!kbps) return 'No cap';
  return kbps >= 1000 ? `${+(kbps / 1000).toFixed(1)} Mbps` : `${kbps} kbps`;
}

/** The address people type: public URL if set, else the first LAN address. */
export function primaryAddress(info: { publicUrl: string | null; lanUrls: string[] }): string | null {
  return info.publicUrl ?? info.lanUrls[0] ?? null;
}

export const PROXY_TABS = [
  { id: 'caddy', label: 'Caddy' },
  { id: 'nginx', label: 'nginx' },
  { id: 'traefik', label: 'Traefik' },
  { id: 'tailscale', label: 'Tailscale' },
] as const;
export type ProxyTab = (typeof PROXY_TABS)[number]['id'];
