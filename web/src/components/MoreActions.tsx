import { useEffect, useId, useRef, useState, type ReactNode } from 'react';

/** Three dots. */
export function IconMoreDots({ size = 20 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <circle cx="5" cy="12" r="1.9" fill="currentColor" />
      <circle cx="12" cy="12" r="1.9" fill="currentColor" />
      <circle cx="19" cy="12" r="1.9" fill="currentColor" />
    </svg>
  );
}

/** Whether a click landed in something the panel opened (a menu list or a dialog drawn elsewhere). */
function inOwnedLayer(t: EventTarget | null): boolean {
  return t instanceof Element && !!t.closest('.menu-pop, [role="dialog"], .modal, .ad-modal');
}

/**
 * "More" on a title page: the less-used actions (trailer, versions, playlists, rating, wrong
 * language, reporting a problem, admin tools) in a panel that opens under a "…" button, so the
 * row itself keeps only what people use every day.
 */
export function MoreActions({ children, label = 'More actions' }: { children: ReactNode; label?: string }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const id = useId();

  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent | TouchEvent) => {
      if (root.current?.contains(e.target as Node) || inOwnedLayer(e.target)) return;
      setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || inOwnedLayer(document.activeElement)) return;
      setOpen(false);
      button.current?.focus();
    };
    document.addEventListener('mousedown', down);
    document.addEventListener('touchstart', down);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('mousedown', down);
      document.removeEventListener('touchstart', down);
      document.removeEventListener('keydown', key);
    };
  }, [open]);

  return (
    <div className="more-actions" ref={root}>
      <button
        ref={button}
        type="button"
        className="btn btn-icon focusable"
        aria-label={label}
        title={label}
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen((o) => !o)}
      >
        <IconMoreDots />
      </button>
      {open && (
        <div id={id} className="more-panel glass-thick" role="group" aria-label={label}>
          {children}
        </div>
      )}
    </div>
  );
}
