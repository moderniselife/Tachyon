import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, getToken } from '../../api/client';
import { usePageTitle } from '../../lib/usePageTitle';
import { errorMessage } from '../api';
import { fmtLogTime, levelTone } from '../format';
import { appendLogs, LEVELS, LOG_CAP, lineMatches, logsToText } from '../logs';
import { useToast } from '../toast';
import { Card, Empty, Field, PageHeader, Pill, useCopy, useDebounced } from '../ui';
import type { LogLevel, LogLine } from '../types';

const MOCK = import.meta.env.VITE_MOCK === '1';

type Level = LogLevel | 'all';

/** Loads the buffer, then follows it: Server-Sent Events, or polling where SSE is unavailable (the mock). */
function useLogTail(level: Level, text: string, live: boolean) {
  const [lines, setLines] = useState<LogLine[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [connected, setConnected] = useState(false);
  const latest = useRef(0);

  useEffect(() => {
    let off = false;
    let es: EventSource | null = null;
    let timer: number | undefined;
    const params = { level: level === 'all' ? undefined : level.toLowerCase(), q: text || undefined };
    setLines([]);
    setError(null);
    latest.current = 0;

    const take = (incoming: LogLine[]) => {
      setLines((cur) => {
        const next = appendLogs(cur, incoming, LOG_CAP);
        if (next.length) latest.current = next[next.length - 1].seq;
        return next;
      });
    };
    const poll = async () => {
      try {
        const r = await api.get<{ lines: LogLine[] }>('/admin/logs', { ...params, limit: 500, after: latest.current || undefined });
        if (!off) {
          take(r.lines);
          setConnected(true);
          setError(null);
        }
      } catch (e) {
        if (!off) setError(errorMessage(e));
      }
    };

    void (async () => {
      await poll();
      if (off || !live) return;
      if (MOCK || typeof EventSource === 'undefined') {
        timer = window.setInterval(() => void poll(), 1500);
        return;
      }
      const qs = new URLSearchParams({ token: getToken() ?? '', limit: '0' });
      if (params.level) qs.set('level', params.level);
      if (text) qs.set('q', text);
      qs.set('after', String(latest.current));
      es = new EventSource(`/api/v1/admin/logs/stream?${qs.toString()}`);
      es.addEventListener('log', (e) => {
        try {
          take([JSON.parse((e as MessageEvent<string>).data) as LogLine]);
        } catch {
          /* ignore a malformed frame */
        }
      });
      es.onopen = () => setConnected(true);
      es.onerror = () => setConnected(false); // EventSource reconnects by itself
    })();

    return () => {
      off = true;
      es?.close();
      if (timer) window.clearInterval(timer);
      setConnected(false);
    };
  }, [level, text, live]);

  return { lines, error, connected, clear: useCallback(() => setLines([]), []) };
}

export default function Logs() {
  usePageTitle('Logs');
  const [level, setLevel] = useState<Level>('all');
  const [text, setText] = useState('');
  const [live, setLive] = useState(true);
  const [follow, setFollow] = useState(true);
  const debounced = useDebounced(text);
  const { lines, error, connected, clear } = useLogTail(level, debounced.trim(), live);
  const copy = useCopy();
  const toast = useToast();
  const box = useRef<HTMLDivElement>(null);
  // The view stays consistent with the filters even for lines that arrived before they changed.
  const shown = useMemo(() => lines.filter((l) => lineMatches(l, level, debounced.trim())), [lines, level, debounced]);

  useEffect(() => {
    const el = box.current;
    if (el && follow) el.scrollTop = el.scrollHeight;
  }, [shown, follow]);

  const onScroll = () => {
    const el = box.current;
    if (!el) return;
    const atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
    setFollow(atEnd);
  };

  return (
    <>
      <PageHeader
        title="Logs"
        subtitle={`The last ${LOG_CAP.toLocaleString('en-US')} lines the server wrote.`}
        actions={
          <>
            <button type="button" className="btn focusable" aria-pressed={live} onClick={() => setLive((v) => !v)}>{live ? 'Pause live tail' : 'Resume live tail'}</button>
            <button type="button" className="btn focusable" onClick={() => copy(logsToText(shown), () => toast.success(`Copied ${shown.length} lines.`), () => toast.error('Could not copy.'))} disabled={!shown.length}>Copy</button>
            <button type="button" className="btn focusable" onClick={clear} disabled={!lines.length}>Clear view</button>
          </>
        }
      />
      <Card pad={false} className="ad-logs-card">
        <div className="ad-toolbar">
          <Field label="Level">
            <select className="field ad-input" value={level} onChange={(e) => setLevel(e.target.value as Level)}>
              <option value="all">All levels</option>
              {LEVELS.filter((l) => l !== 'TRACE').map((l) => <option key={l} value={l}>{l[0] + l.slice(1).toLowerCase()} and above</option>)}
            </select>
          </Field>
          <Field label="Contains"><input className="field ad-input" type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder="Filter text" /></Field>
          <div className="ad-tail-state" role="status">
            <i className={`ad-dot is-${!live ? 'muted' : connected ? 'ok' : 'warn'}`} aria-hidden="true" />
            {!live ? 'Paused' : connected ? 'Live' : 'Connecting…'}
          </div>
        </div>
        {error && <p className="ad-err ad-pad" role="alert">{error}</p>}
        <div className="ad-logs" ref={box} onScroll={onScroll} role="log" aria-label="Server log" aria-live="off" tabIndex={0}>
          {shown.length === 0 ? (
            <Empty>No log lines match.</Empty>
          ) : (
            shown.map((l) => (
              <div key={l.seq} className={`ad-log is-${l.level.toLowerCase()}`}>
                <time dateTime={l.time}>{fmtLogTime(l.time)}</time>
                <Pill tone={levelTone(l.level)}>{l.level}</Pill>
                <span className="ad-log-target">{l.target}</span>
                <span className="ad-log-msg">{l.message}</span>
              </div>
            ))
          )}
        </div>
        {!follow && live && <button type="button" className="btn btn-sm ad-jump focusable" onClick={() => { setFollow(true); const el = box.current; if (el) el.scrollTop = el.scrollHeight; }}>Jump to newest</button>}
      </Card>
    </>
  );
}
