import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { WatchedButton, useWatchedToggle } from './WatchedButton';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.useRealTimers();
});

function Page({ server, send, all }: { server: boolean; send: (to: boolean) => Promise<unknown>; all?: boolean }) {
  const w = useWatchedToggle(server, send);
  return (
    <div>
      <WatchedButton watched={w.watched} onClick={w.toggle} all={all} />
      <p role="status">{w.note}</p>
    </div>
  );
}

function mount(ui: React.ReactNode) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(ui));
  return host;
}

const button = () => host!.querySelector('button') as HTMLButtonElement;
const note = () => host!.querySelector('[role=status]')!.textContent;

describe('WatchedButton', () => {
  it('turns into a tick and Watched at once, says so, and goes back on unmark', async () => {
    vi.useFakeTimers();
    const send = vi.fn().mockResolvedValue(undefined);
    mount(<Page server={false} send={send} />);
    expect(button().textContent).toBe('Mark watched');
    expect(button().querySelector('svg')).toBeNull();
    await act(async () => button().click());
    expect(send).toHaveBeenCalledWith(true);
    expect(button().textContent).toBe('Watched');
    expect(button().querySelector('svg')).not.toBeNull();
    expect(button().getAttribute('aria-pressed')).toBe('true');
    expect(note()).toBe('Marked as watched');
    await act(async () => button().click());
    expect(send).toHaveBeenLastCalledWith(false);
    expect(button().textContent).toBe('Mark watched');
    expect(note()).toBe('Marked as unwatched');
    await act(async () => { vi.advanceTimersByTime(4100); });
    expect(note()).toBe('');
  });

  it('puts the button back when the server says no', async () => {
    const send = vi.fn().mockRejectedValue(new Error('no'));
    mount(<Page server={false} send={send} />);
    await act(async () => button().click());
    expect(button().textContent).toBe('Mark watched');
    expect(note()).toContain("didn't go through");
  });

  it('says All watched for a show', () => {
    mount(<Page server send={vi.fn()} all />);
    expect(button().textContent).toBe('All watched');
    expect(button().querySelector('svg')).not.toBeNull();
  });
});
