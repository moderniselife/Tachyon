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

/**
 * How long each step of the test may take. A slow link must not make the test slow: it stops
 * reading at the budget and works with what arrived.
 */
export const PINGS = 3;
export const PING_BUDGET_MS = 2000;
export const DOWNLOAD_BUDGET_MS = 3000;
export const MAX_READS = 3;
/** A device this fast needs no more reading: nothing plays faster than this. */
export const ENOUGH_MBPS = 60;
/** The server's own limit on a title test (it reads from the source for at most 6 seconds). */
export const TITLE_TEST_MS = 12_000;

/** Whether to take another download after `reads` of them in `elapsedMs`, the last at `mbps`. */
export function moreReads(reads: number, elapsedMs: number, mbps: number): boolean {
  return reads < MAX_READS && elapsedMs < DOWNLOAD_BUDGET_MS && mbps < ENOUGH_MBPS;
}

/** Mbit/s of `bytes` read in `ms`; 0 when nothing measurable arrived. */
export function mbpsOf(bytes: number, ms: number): number {
  return bytes > 0 && ms > 0 ? (bytes * 8) / (ms / 1000) / 1e6 : 0;
}

/** `signal`, and also aborted after `ms`. */
function within(signal: AbortSignal, ms: number): { signal: AbortSignal; done: () => void } {
  const ctl = new AbortController();
  const stop = () => ctl.abort();
  if (signal.aborted) stop();
  signal.addEventListener('abort', stop, { once: true });
  const timer = setTimeout(stop, ms);
  return { signal: ctl.signal, done: () => { clearTimeout(timer); signal.removeEventListener('abort', stop); } };
}

/** Delay (round trip) and download speed between this device and the server. */
export async function measureDevice(signal: AbortSignal, step: (line: string) => void): Promise<{ mbps: number; pingMs: number }> {
  step('Measuring the delay…');
  const pings: number[] = [];
  const pingStart = performance.now();
  for (let i = 0; i < PINGS && (i === 0 || performance.now() - pingStart < PING_BUDGET_MS); i++) {
    const t = performance.now();
    const r = await authFetch('/connection/ping', undefined, signal);
    if (!r.ok) throw new Error('The server did not answer.');
    pings.push(performance.now() - t);
  }
  step('Measuring the download speed…');
  const began = performance.now();
  let bytes = 0;
  let readMs = 0;
  let reads = 0;
  let mbps = 0;
  while (reads === 0 || moreReads(reads, performance.now() - began, mbps)) {
    // each read ends at the budget, whatever has arrived by then counts
    const left = Math.max(300, DOWNLOAD_BUDGET_MS - (performance.now() - began));
    const w = within(signal, left);
    let got = 0;
    let took = 0;
    try {
      const r = await authFetch('/connection/test', { bytes: 8 * 1024 * 1024 }, w.signal);
      if (!r.ok || !r.body) throw new Error('The server did not send the test data.');
      const reader = r.body.getReader();
      let first: number | null = null;
      let firstBytes = 0;
      try {
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          if (first === null) {
            first = performance.now();
            firstBytes = value.length;
          }
          got += value.length;
        }
      } catch (e) {
        // the budget ran out mid-read: keep what came; the person leaving is not a result
        if (signal.aborted) throw e;
      }
      if (first !== null) {
        took = performance.now() - first;
        got -= firstBytes;
      }
    } catch (e) {
      if (signal.aborted || !(e instanceof DOMException)) throw e;
    } finally {
      w.done();
    }
    reads++;
    bytes += got;
    readMs += took;
    mbps = mbpsOf(bytes, readMs);
  }
  return { mbps, pingMs: median(pings) };
}

/**
 * The whole test: this device to the server, then (given a title) the server to where the title is
 * stored. `titleId` null tests the title this profile played last, when there is one. The title
 * lookup runs while the device is measured, and the device's own verdict while the server reads
 * from the source.
 */
export async function runConnectionTest(
  opts: { titleId?: string | null; useLastPlayed?: boolean; signal: AbortSignal; step: (line: string) => void },
): Promise<ConnectionResult> {
  const { signal, step } = opts;
  const wantLast = !opts.titleId && !!opts.useLastPlayed;
  const last = wantLast
    ? api.get<{ titleId: string | null; name: string | null }>('/connection/sample-title', undefined, signal)
    : null;
  last?.catch(() => undefined);
  const m = await measureDevice(signal, step);
  const query = { mbps: m.mbps.toFixed(2), pingMs: Math.round(m.pingMs) };
  const verdict = api.get<{ verdict: ConnectionVerdict }>('/connection/verdict', query, signal);
  verdict.catch(() => undefined);
  let titleId = opts.titleId ?? null;
  let titleName: string | null = null;
  if (last) {
    const l = await last;
    titleId = l.titleId;
    titleName = l.name;
  }
  if (!titleId) return { device: { ...m, verdict: (await verdict).verdict }, title: null, titleName };
  step('Testing the server’s link to where this is stored…');
  const w = within(signal, TITLE_TEST_MS);
  try {
    const [title, v] = await Promise.all([
      api.get<TitleConnectionTest>(`/titles/${titleId}/connection-test`, { clientMbps: query.mbps, pingMs: query.pingMs }, w.signal),
      verdict,
    ]);
    return { device: { ...m, verdict: v.verdict }, title, titleName };
  } catch (e) {
    if (!signal.aborted && e instanceof DOMException) throw new Error('The server took too long to read this from where it is stored.', { cause: e });
    throw e;
  } finally {
    w.done();
  }
}
