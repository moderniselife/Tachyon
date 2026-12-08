import { useState } from 'react';
import { readStore, writeStore } from '../lib/storage';
import { useUpdate } from './api';
import { bannerVisible, DISMISS_KEY, installLabel, summarizeNotes } from './update';
import { useCopy } from './ui';
import { useToast } from './toast';

/** "A new version is available", with the command that upgrades this install. Nothing replaces itself. */
export default function UpdateBanner() {
  const q = useUpdate();
  const [dismissed, setDismissed] = useState(() => readStore(DISMISS_KEY));
  const [open, setOpen] = useState(false);
  const copy = useCopy();
  const toast = useToast();
  const u = q.data;
  if (!u || !bannerVisible(u, dismissed)) return null;
  const notes = summarizeNotes(u.notes);
  return (
    <section className="ad-update" aria-label="Update available">
      <div className="ad-update-head">
        <div>
          <strong>Tachyon {u.latest} is available</strong>
          <span className="ad-hint"> · you have {u.current} · {installLabel(u.install.method)}</span>
        </div>
        <div className="ad-head-actions">
          <button type="button" className="btn btn-sm focusable" aria-expanded={open} onClick={() => setOpen((o) => !o)}>{open ? 'Hide' : 'How to update'}</button>
          {u.url && <a className="btn btn-sm focusable" href={u.url} target="_blank" rel="noreferrer">Release notes</a>}
          <button type="button" className="btn btn-sm focusable" onClick={() => { writeStore(DISMISS_KEY, u.latest); setDismissed(u.latest); }}>Dismiss</button>
        </div>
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
    </section>
  );
}
