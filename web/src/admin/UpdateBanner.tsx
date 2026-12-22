import { useState } from 'react';
import { readStore, writeStore } from '../lib/storage';
import { useUpdate } from './api';
import { bannerVisible, DISMISS_KEY, installLabel, summarizeNotes } from './update';
import type { UpdateInfo } from './types';
import { Dot, useCopy } from './ui';
import { useToast } from './toast';

/** Whether a newer version is out that this browser hasn't dismissed. */
export function useUpdateNotice() {
  const q = useUpdate();
  const [dismissed, setDismissed] = useState(() => readStore(DISMISS_KEY));
  const update = q.data && bannerVisible(q.data, dismissed) ? q.data : null;
  const dismiss = () => {
    if (!update) return;
    writeStore(DISMISS_KEY, update.latest);
    setDismissed(update.latest);
  };
  return { update, dismiss };
}

/** "A new version is ready", with the command that upgrades this install. Nothing replaces itself. */
export default function UpdateRow({ update: u, dismiss }: { update: UpdateInfo; dismiss: () => void }) {
  const [open, setOpen] = useState(false);
  const copy = useCopy();
  const toast = useToast();
  const notes = summarizeNotes(u.notes);
  return (
    <li className={open ? 'is-open' : undefined}>
      <Dot tone="accent" />
      <div className="ad-needs-text">
        <strong>Tachyon {u.latest} is available</strong>
        <span>You have {u.current}. {installLabel(u.install.method)}.</span>
      </div>
      <div className="ad-needs-acts">
        <button type="button" className="btn btn-sm btn-text focusable" onClick={dismiss}>Dismiss</button>
        {u.url && <a className="btn btn-sm focusable" href={u.url} target="_blank" rel="noreferrer">Release notes</a>}
        <button type="button" className="btn btn-sm focusable" aria-expanded={open} onClick={() => setOpen((o) => !o)}>{open ? 'Hide' : 'How to update'}</button>
      </div>
      {open && (
        <div className="ad-update-body">
          <p className="ad-note">{u.install.note} Tachyon never replaces its own files; run the command yourself.</p>
          <pre className="ad-code"><code>{u.install.command}</code></pre>
          {u.install.alternative && <pre className="ad-code"><code>{u.install.alternative}</code></pre>}
          <button type="button" className="btn btn-sm focusable" onClick={() => copy(u.install.command, () => toast.success('Copied.'), () => toast.error('Could not copy.'))}>Copy command</button>
          {notes.length > 0 && <ul className="ad-lines">{notes.map((n) => <li key={n}><span>{n}</span></li>)}</ul>}
        </div>
      )}
    </li>
  );
}
