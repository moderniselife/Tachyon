import { useEffect, useRef, useState } from 'react';
import { ApiError } from '../api/client';
import { runConnectionTest, speedText, type ConnectionResult } from '../api/connection';

type State = { kind: 'idle' } | { kind: 'running'; line: string } | { kind: 'done'; result: ConnectionResult } | { kind: 'error'; message: string };

function errorText(e: unknown): string {
  if (e instanceof ApiError) return e.status === 429 ? e.message : `${e.message} Try again in a moment.`;
  if (e instanceof Error && e.message) return `${e.message} Check that you are online and try again.`;
  return 'The test did not finish. Check that you are online and try again.';
}

/** The result, in plain words: what each part measured and which one is slow. */
export function ConnectionResultView({ result }: { result: ConnectionResult }) {
  const { device, title } = result;
  const verdict = title ? title.verdict : device.verdict;
  return (
    <div className="conn-result" role="status">
      <p className="conn-verdict">{verdict.text}</p>
      <dl className="conn-rows">
        <div><dt>Your device to Tachyon</dt><dd>{speedText(device.mbps)}, delay {Math.round(device.pingMs)} ms</dd></div>
        {title && title.sourceTested && title.sourceMbps !== null && (
          <div>
            <dt>Tachyon to where this is stored</dt>
            <dd>{speedText(title.sourceMbps)}{title.firstByteMs !== null ? `, first data after ${title.firstByteMs} ms` : ''}</dd>
          </div>
        )}
        {title && <div><dt>Stored on</dt><dd>{title.sourceLabel}{title.sourceTested ? '' : ' (not tested from here)'}</dd></div>}
        {title && title.verdict.needMbps !== null && <div><dt>This needs about</dt><dd>{title.verdict.needMbps.toFixed(1)} Mbit/s</dd></div>}
        {result.titleName && <div><dt>Tested with</dt><dd>{result.titleName}</dd></div>}
      </dl>
    </div>
  );
}

/**
 * Runs the connection test on a button press. With a `titleId` it also tests the server's link to
 * where that title is stored; `useLastPlayed` (Settings) picks the title played last instead.
 */
export function ConnectionTest({ titleId, useLastPlayed = false, label = 'Run connection test', autoStart = false }: { titleId?: string; useLastPlayed?: boolean; label?: string; autoStart?: boolean }) {
  const [state, setState] = useState<State>({ kind: 'idle' });
  const abort = useRef<AbortController | null>(null);
  useEffect(() => () => abort.current?.abort(), []);

  const start = () => {
    abort.current?.abort();
    const ctl = new AbortController();
    abort.current = ctl;
    setState({ kind: 'running', line: 'Starting…' });
    runConnectionTest({ titleId, useLastPlayed, signal: ctl.signal, step: (line) => !ctl.signal.aborted && setState({ kind: 'running', line }) })
      .then((result) => !ctl.signal.aborted && setState({ kind: 'done', result }))
      .catch((e: unknown) => !ctl.signal.aborted && setState({ kind: 'error', message: errorText(e) }));
  };
  const started = useRef(false);
  useEffect(() => {
    if (autoStart && !started.current) {
      started.current = true;
      start();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const running = state.kind === 'running';
  return (
    <div className="conn-test">
      {state.kind === 'running' && <p className="set-note" role="status">{state.line}</p>}
      {state.kind === 'error' && <p className="set-note is-error" role="alert">{state.message}</p>}
      {state.kind === 'done' && <ConnectionResultView result={state.result} />}
      <div className="set-actions">
        <button type="button" className="btn btn-primary focusable" disabled={running} onClick={start}>
          {running ? 'Testing…' : state.kind === 'idle' ? label : 'Test again'}
        </button>
      </div>
    </div>
  );
}

/** The sheet a title page or the player opens: "Test playback connection". */
export function ConnectionTestSheet({ titleId, onClose }: { titleId: string; onClose: () => void }) {
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    closeRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      previous?.focus();
    };
  }, [onClose]);
  return (
    <div className="ways-scrim conn-scrim" role="presentation" onClick={(e) => { e.stopPropagation(); onClose(); }}>
      <div className="ways-sheet glass-thick" role="dialog" aria-modal="true" aria-label="Test playback connection" onClick={(e) => e.stopPropagation()}>
        <div className="ways-head">
          <h2>Test playback connection</h2>
          <button ref={closeRef} type="button" className="btn focusable" onClick={onClose}>Close</button>
        </div>
        <p className="ways-note">Checks your connection to Tachyon and Tachyon’s connection to where this is stored, and tells you which one is slow. It takes about 15 seconds and does not start playback.</p>
        <ConnectionTest titleId={titleId} label="Start the test" autoStart />
      </div>
    </div>
  );
}

/** A button that opens the sheet, for "more" menus and the player's info panel. */
export function TestConnectionButton({ titleId, className = 'btn focusable' }: { titleId: string; className?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className={className} aria-haspopup="dialog" onClick={() => setOpen(true)}>Test playback connection</button>
      {open && <ConnectionTestSheet titleId={titleId} onClose={() => setOpen(false)} />}
    </>
  );
}
