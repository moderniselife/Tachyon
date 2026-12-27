import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { tunePromptAction, useTunePrompt } from '../api/taste';

/** The occasional card on Home asking for a few ratings; the server says when. */
export function TunePrompt() {
  const { data } = useTunePrompt();
  const [gone, setGone] = useState(false);
  const show = !!data?.show && !gone;
  useEffect(() => {
    if (show) tunePromptAction('shown').catch(() => {});
  }, [show]);
  if (!show) return null;
  return (
    <aside className="tune-prompt" aria-label="Tune your recommendations">
      <strong>Help Tachyon pick better: rate a few titles</strong>
      <Link to="/tune" className="btn btn-primary focusable" onClick={() => setGone(true)}>Rate titles</Link>
      <button type="button" className="btn focusable" onClick={() => setGone(true)}>Not now</button>
      <button type="button" className="btn btn-ghost focusable" onClick={() => { setGone(true); tunePromptAction('never').catch(() => {}); }}>Don’t ask again</button>
    </aside>
  );
}
