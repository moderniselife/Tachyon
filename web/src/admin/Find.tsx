import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { useSettings } from './api';
import { findInAdmin } from './search';

/** Jump to any admin page or server setting by name (⌘K or Ctrl K). */
export default function Find({ onClose }: { onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [q, setQ] = useState('');
  const settings = useSettings();
  const navigate = useNavigate();
  const { groups, settings: hits } = findInAdmin(q, settings.data?.settings);
  const first = q.trim() ? (hits.length && !groups.length ? hits[0].to : groups[0]?.pages[0]?.to) : undefined;

  useEffect(() => {
    const d = ref.current;
    if (d && !d.open && typeof d.showModal === 'function') d.showModal();
    return () => {
      if (d?.open) d.close();
    };
  }, []);

  /** Up and down walk the results without leaving the keyboard. */
  const move = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const all = [...(ref.current?.querySelectorAll<HTMLElement>('input, [data-hit]') ?? [])];
    const next = all[all.indexOf(document.activeElement as HTMLElement) + (e.key === 'ArrowDown' ? 1 : -1)];
    if (!next) return;
    e.preventDefault();
    e.stopPropagation();
    next.focus();
  };

  return (
    <dialog
      ref={ref}
      className="ad-find"
      aria-label="Find a page or setting"
      onKeyDown={move}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onMouseDown={(e) => {
        if (e.target === ref.current) onClose();
      }}
    >
      <div className="ad-find-card">
        <form
          className="ad-find-bar"
          onSubmit={(e) => {
            e.preventDefault();
            if (!first) return;
            onClose();
            navigate(first);
          }}
        >
          <FindIcon />
          <input autoFocus value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a page or setting" aria-label="Find a page or setting" enterKeyHint="go" autoComplete="off" spellCheck={false} />
          <button type="button" className="btn btn-sm focusable" onClick={onClose}>Close</button>
        </form>
        <div className="ad-find-body">
          {hits.length > 0 && (
            <section className="ad-find-settings">
              <h2>Settings</h2>
              {hits.map((s) => (
                <Link key={s.key} data-hit to={s.to} onClick={onClose} className="ad-find-setting focusable"><span>{s.label}</span><small>{s.where}</small></Link>
              ))}
            </section>
          )}
          <div className="ad-find-pages">
            {groups.map((g) => (
              <section key={g.label}>
                <h2>{g.label}</h2>
                {g.pages.map((p) => <Link key={p.to} data-hit to={p.to} onClick={onClose} className="ad-find-page focusable">{p.label}</Link>)}
              </section>
            ))}
          </div>
          {!groups.length && !hits.length && <p className="ad-muted" role="status">No page or setting by that name.</p>}
        </div>
      </div>
    </dialog>
  );
}

export function FindIcon({ size = 18 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" aria-hidden="true">
      <circle cx="11" cy="11" r="6.5" />
      <path d="M16 16l4.5 4.5" />
    </svg>
  );
}
