import { api } from '../api/client';
import { hostInfo, onHostEvent } from './hostBridge';

/** The report the server's log shows for a run that ended while playing with no error (nothing else can record that). */
export function previousRunReport(text: string, platform: string, version?: string) {
  return {
    app: 'xbox',
    version: version ?? null,
    device: platform === 'xbox' ? 'Windows.Xbox (web app host)' : 'Windows PC (web app host)',
    screen: 'player',
    error: 'The app ended while playing, with no error: ' + text.split('\n')[0].slice(0, 300),
    details: text,
  };
}

/** Sends the host's "last run ended while playing" note to the server, once. Call when signed in. */
export function watchHostCrashNotes(): () => void {
  return onHostEvent((e) => {
    if (e.type !== 'previousRun') return;
    const h = hostInfo();
    void api.post('/clients/crashes', previousRunReport(e.text, h?.platform ?? 'xbox', h?.version)).catch(() => undefined);
  });
}
