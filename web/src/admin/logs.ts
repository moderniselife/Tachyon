import type { LogLevel, LogLine } from './types';

export const LOG_CAP = 5000;
export const LEVELS: LogLevel[] = ['TRACE', 'DEBUG', 'INFO', 'WARN', 'ERROR'];

/** Appends new lines to the viewer's list, skipping ones already there and keeping the newest `cap`. */
export function appendLogs(existing: readonly LogLine[], incoming: readonly LogLine[], cap: number = LOG_CAP): LogLine[] {
  const last = existing.length ? existing[existing.length - 1].seq : 0;
  const fresh = incoming.filter((l) => l.seq > last).sort((a, b) => a.seq - b.seq);
  if (!fresh.length) return existing as LogLine[];
  const all = existing.concat(fresh);
  return all.length > cap ? all.slice(all.length - cap) : all;
}

export function levelAtLeast(line: LogLevel, min: LogLevel | 'all'): boolean {
  return min === 'all' || LEVELS.indexOf(line) >= LEVELS.indexOf(min);
}

/** Same rule as the server: message or target contains the text, ignoring case. */
export function lineMatches(l: LogLine, level: LogLevel | 'all', text: string): boolean {
  if (!levelAtLeast(l.level, level)) return false;
  const t = text.trim().toLowerCase();
  return !t || l.message.toLowerCase().includes(t) || l.target.toLowerCase().includes(t);
}

export function logsToText(lines: readonly LogLine[]): string {
  return lines.map((l) => `${l.time} ${l.level.padEnd(5)} ${l.target}: ${l.message}`).join('\n');
}
