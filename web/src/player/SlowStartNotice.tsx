import { useSlowStartNotice, type HeavyKind } from '../lib/slowStart';

/** The plain notice under the spinner while a video is slow to start. Never blocks anything. */
export function SlowStartNotice({ starting, heavy = null }: { starting: boolean; heavy?: HeavyKind }) {
  const text = useSlowStartNotice(starting, heavy);
  if (!text) return null;
  return <div className="pl-slow" role="status" aria-live="polite">{text}</div>;
}
