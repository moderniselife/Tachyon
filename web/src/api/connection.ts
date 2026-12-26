import { api, authFetch } from './client';

/** What the numbers mean, in the server's words (the same in every app). */
export interface ConnectionVerdict {
  code: string;
  text: string;
  needMbps: number | null;
}

export interface TitleConnectionTest {
  titleId: string;
  fileId: string;
  /** `local`, `remote` or `friend`. */
  sourceKind: string;
  /** Where the file lives, in words. */
  sourceLabel: string;
  bitrateMbps: number | null;
  sourceMbps: number | null;
  firstByteMs: number | null;
  sampleBytes: number | null;
  sourceTested: boolean;
  clientMbps: number | null;
  pingMs: number | null;
  verdict: ConnectionVerdict;
}

export interface DeviceTest {
  mbps: number;
  pingMs: number;
  verdict: ConnectionVerdict;
}

export interface ConnectionResult {
  device: DeviceTest;
  /** Absent when no title was tested. */
  title: TitleConnectionTest | null;
  /** The title was named by the app (Settings tests the one played last). */
  titleName: string | null;
}

const median = (xs: number[]): number => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length === 0 ? 0 : s[Math.floor(s.length / 2)];
};

/** Mbit/s and MB/s for a line of text. */
export function speedText(mbps: number): string {
  const m = mbps >= 100 ? Math.round(mbps).toString() : mbps.toFixed(1);
  return `${m} Mbit/s (${(mbps / 8).toFixed(1)} MB/s)`;
}

/** Delay (round trip) and download speed between this device and the server. */
export async function measureDevice(signal: AbortSignal, step: (line: string) => void): Promise<{ mbps: number; pingMs: number }> {
  step('Measuring the delay…');
  const pings: number[] = [];
  for (let i = 0; i < 5; i++) {
    const t = performance.now();
    const r = await authFetch('/connection/ping', undefined, signal);
    if (!r.ok) throw new Error('The server did not answer.');
    pings.push(performance.now() - t);
  }
  step('Measuring the download speed…');
  const began = performance.now();
  let bytes = 0;
  let readMs = 0;
  for (let i = 0; i < 4 && performance.now() - began < 5000; i++) {
    const r = await authFetch('/connection/test', { bytes: 8 * 1024 * 1024 }, signal);
    if (!r.ok || !r.body) throw new Error('The server did not send the test data.');
    const reader = r.body.getReader();
    let first: number | null = null;
    let firstBytes = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (first === null) {
        first = performance.now();
        firstBytes = value.length;
      }
      bytes += value.length;
    }
    if (first !== null) {
      readMs += performance.now() - first;
      bytes -= firstBytes;
    }
  }
  const mbps = bytes > 0 && readMs > 0 ? (bytes * 8) / (readMs / 1000) / 1e6 : 0;
  return { mbps, pingMs: median(pings) };
}

/**
 * The whole test: this device to the server, then (given a title) the server to where the title is
 * stored. `titleId` null tests the title this profile played last, when there is one.
 */
export async function runConnectionTest(
  opts: { titleId?: string | null; useLastPlayed?: boolean; signal: AbortSignal; step: (line: string) => void },
): Promise<ConnectionResult> {
  const { signal, step } = opts;
  const m = await measureDevice(signal, step);
  const v = await api.get<{ verdict: ConnectionVerdict }>('/connection/verdict', { mbps: m.mbps.toFixed(2), pingMs: Math.round(m.pingMs) }, signal);
  const device: DeviceTest = { ...m, verdict: v.verdict };
  let titleId = opts.titleId ?? null;
  let titleName: string | null = null;
  if (!titleId && opts.useLastPlayed) {
    const last = await api.get<{ titleId: string | null; name: string | null }>('/connection/sample-title', undefined, signal);
    titleId = last.titleId;
    titleName = last.name;
  }
  if (!titleId) return { device, title: null, titleName };
  step('Testing the server’s link to where this is stored…');
  const title = await api.get<TitleConnectionTest>(`/titles/${titleId}/connection-test`, { clientMbps: m.mbps.toFixed(2), pingMs: Math.round(m.pingMs) }, signal);
  return { device, title, titleName };
}
