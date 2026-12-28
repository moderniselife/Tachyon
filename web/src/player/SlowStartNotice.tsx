import { RESUME_NOTICE } from '../lib/resumeAfterRestart';
import { useSlowStartNotice, type HeavyKind } from '../lib/slowStart';

/** The plain notice under the spinner while a video is slow to start. Never blocks anything. */
export function SlowStartNotice({ starting, heavy = null, resumed = false }: { starting: boolean; heavy?: HeavyKind; resumed?: boolean }) {
  const text = useSlowStartNotice(starting, heavy);
  // After a restart the wait is explained from the start, not after 5 s.
  const shown = resumed && starting ? RESUME_NOTICE : text;
  if (!shown) return null;
  return <div className="pl-slow" role="status" aria-live="polite">{shown}</div>;
}
