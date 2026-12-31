import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { START_STAGE_POLL_MS, stepLine, useStartStage } from './startStage';

const get = vi.fn();
vi.mock('../api/client', () => ({ api: { get: (...a: unknown[]) => get(...a) } }));

function Probe({ id, active }: { id: string | null; active: boolean }) {
  const s = useStartStage(id, active);
  return <div>{s ? stepLine(s) : 'plain'}</div>;
}

describe('stepLine', () => {
  it('says the step, the count and the label', () => {
    expect(stepLine({ stage: 2, steps: 3, label: 'Fetching the first part', ready: false })).toBe('Step 2 of 3 · Fetching the first part');
  });
});

describe('useStartStage', () => {
  let root: Root; let host: HTMLDivElement;
  beforeEach(() => { vi.useFakeTimers(); get.mockReset(); host = document.createElement('div'); document.body.append(host); root = createRoot(host); });
  afterEach(() => { act(() => root.unmount()); host.remove(); vi.useRealTimers(); });
  const flush = async () => { await act(async () => { await Promise.resolve(); await Promise.resolve(); }); };

  it('shows the step and follows it until ready', async () => {
    get.mockResolvedValueOnce({ stage: 1, steps: 3, label: 'Contacting storage', ready: false })
      .mockResolvedValueOnce({ stage: 3, steps: 3, label: 'Preparing the stream', ready: true });
    act(() => root.render(<Probe id="abc" active />));
    await flush();
    expect(host.textContent).toBe('Step 1 of 3 · Contacting storage');
    await act(async () => { vi.advanceTimersByTime(START_STAGE_POLL_MS); });
    await flush();
    expect(host.textContent).toBe('Step 3 of 3 · Preparing the stream');
    await act(async () => { vi.advanceTimersByTime(START_STAGE_POLL_MS * 3); });
    expect(get).toHaveBeenCalledTimes(2);
  });

  it('keeps the plain spinner on an older server', async () => {
    get.mockRejectedValue(new Error('404'));
    act(() => root.render(<Probe id="abc" active />));
    await flush();
    await act(async () => { vi.advanceTimersByTime(START_STAGE_POLL_MS * 3); });
    expect(host.textContent).toBe('plain');
    expect(get).toHaveBeenCalledTimes(1);
  });

  it('asks nothing when it is not starting', async () => {
    act(() => root.render(<Probe id="abc" active={false} />));
    await flush();
    expect(get).not.toHaveBeenCalled();
  });
});
