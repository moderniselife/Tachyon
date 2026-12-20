import { hostInfo, sendToHost } from './hostBridge';

/**
 * "Switch server" for the apps that wrap this web UI (the Linux/Windows desktop app and the Xbox app): they hold the
 * server's address and a list of servers, each keeping its own sign-in. Returns the function that opens that list, or
 * null in a browser, where the address bar is the server and there is nothing to switch.
 */
export function serverSwitcher(): (() => void) | null {
  if (typeof window === 'undefined') return null;
  const desktop = (window as unknown as { tachyonDesktop?: { showServers?: () => void } }).tachyonDesktop;
  if (desktop && typeof desktop.showServers === 'function') return () => desktop.showServers?.();
  if (hostInfo()) return () => void sendToHost({ type: 'servers' });
  return null;
}
