import { afterEach, describe, expect, it, vi } from 'vitest';
import { serverSwitcher } from './serverSwitch';

type W = { tachyonDesktop?: unknown; chrome?: unknown; __tachyonHost?: unknown };
afterEach(() => {
  const w = window as unknown as W;
  delete w.tachyonDesktop;
  delete w.chrome;
  delete w.__tachyonHost;
});

describe('serverSwitcher', () => {
  it('is nothing in a plain browser', () => {
    expect(serverSwitcher()).toBeNull();
  });

  it('opens the desktop app\'s server list', () => {
    const showServers = vi.fn();
    (window as unknown as W).tachyonDesktop = { showServers };
    serverSwitcher()?.();
    expect(showServers).toHaveBeenCalledOnce();
  });

  it('asks the Xbox app host for its server list', () => {
    const postMessage = vi.fn();
    (window as unknown as W).chrome = { webview: { postMessage, addEventListener: vi.fn(), removeEventListener: vi.fn() } };
    (window as unknown as W).__tachyonHost = { platform: 'xbox' };
    serverSwitcher()?.();
    expect(postMessage).toHaveBeenCalledWith({ tachyon: 'v1', type: 'servers' });
  });
});
