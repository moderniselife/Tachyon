import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { ConnectionResultView, ConnectionTest } from './ConnectionTest';
import type { ConnectionResult } from '../api/connection';
import * as conn from '../api/connection';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.restoreAllMocks();
});

function mount(ui: React.ReactNode) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(ui));
}

const result: ConnectionResult = {
  device: { mbps: 80, pingMs: 24, verdict: { code: 'fast_4k', text: 'Your connection to Tachyon is fast: enough for 4K.', needMbps: null } },
  titleName: 'Heat',
  title: {
    titleId: '1', fileId: '2', sourceKind: 'remote', sourceLabel: 'a remote store (WebDAV, a cloud drive or a debrid service)',
    bitrateMbps: 8, sourceMbps: 9.5, firstByteMs: 420, sampleBytes: 6_000_000, sourceTested: true, clientMbps: 80, pingMs: 24,
    verdict: { code: 'source_slow', text: "The server's link to where this is stored is the slow part (9.5 Mbit/s; this needs about 12.0 Mbit/s).", needMbps: 12 },
  },
};

describe('ConnectionResultView', () => {
  it('shows the server verdict and both speeds', () => {
    mount(<ConnectionResultView result={result} />);
    const t = host!.textContent ?? '';
    expect(t).toContain('is the slow part');
    expect(t).toContain('80.0 Mbit/s (10.0 MB/s), delay 24 ms');
    expect(t).toContain('9.5 Mbit/s (1.2 MB/s), first data after 420 ms');
    expect(t).toContain('Heat');
  });

  it('shows only the device when no title was tested', () => {
    mount(<ConnectionResultView result={{ ...result, title: null, titleName: null }} />);
    expect(host!.textContent).toContain('enough for 4K');
    expect(host!.textContent).not.toContain('where this is stored');
  });
});

describe('ConnectionTest', () => {
  it('runs on a press and shows the result', async () => {
    vi.spyOn(conn, 'runConnectionTest').mockResolvedValue(result);
    mount(<ConnectionTest useLastPlayed />);
    const btn = host!.querySelector('button')!;
    expect(btn.textContent).toBe('Run connection test');
    await act(async () => btn.click());
    expect(host!.textContent).toContain('is the slow part');
    expect(host!.querySelector('button')!.textContent).toBe('Test again');
  });

  it('says what to do when it fails', async () => {
    vi.spyOn(conn, 'runConnectionTest').mockRejectedValue(new Error('The server did not answer.'));
    mount(<ConnectionTest />);
    await act(async () => host!.querySelector('button')!.click());
    expect(host!.querySelector('[role="alert"]')!.textContent).toContain('Check that you are online');
  });
});
