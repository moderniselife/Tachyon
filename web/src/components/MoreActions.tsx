import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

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
 * "More" on a title page: the less-used actions (versions, playlists, rating, wrong
 * language, reporting a problem, admin tools) in a panel that opens under a "…" button, so the
 * row itself keeps only what people use every day.
 */
export function MoreActions({ children, label = 'More actions' }: { children: ReactNode; label?: string }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const id = useId();

  // The panel is drawn in a portal on <body>. The title page sheet is a frosted-glass panel
  // (backdrop-filter), and inside one a "position: fixed" child is placed against the sheet, not
  // the screen: on a phone the panel ended up far below the visible page, so the button seemed to
  // do nothing. On <body> it sits where it should; on wider screens it hangs under the button.
  const [pos, setPos] = useState<CSSProperties | null>(null);
  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    const place = () => {
      const r = button.current?.getBoundingClientRect();
      if (!r) return;
      const mobile = document.documentElement.dataset.mode === 'mobile';
      if (mobile) setPos({});
      else setPos({ position: 'fixed', top: r.bottom + 10, left: Math.max(8, Math.min(r.left, window.innerWidth - 8 - (panel.current?.offsetWidth ?? 280))) });
    };
    place();
    window.addEventListener('resize', place);
    window.addEventListener('scroll', place, true);
    return () => {
      window.removeEventListener('resize', place);
      window.removeEventListener('scroll', place, true);
    };
  }, [open]);

  // Once drawn, pull it back inside the screen if it would run off the right edge.
  useLayoutEffect(() => {
    const el = panel.current;
    if (!open || !pos || pos.position !== 'fixed' || !el) return;
    const over = el.getBoundingClientRect().right - (window.innerWidth - 8);
    if (over > 0) el.style.left = `${Math.max(8, (pos.left as number) - over)}px`;
  }, [open, pos]);

  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent | TouchEvent) => {
      if (root.current?.contains(e.target as Node) || panel.current?.contains(e.target as Node) || inOwnedLayer(e.target)) return;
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
      {open && pos && createPortal(
        <div id={id} ref={panel} className="more-panel glass-thick" role="group" aria-label={label} style={pos}>
          {children}
        </div>,
        document.body,
      )}
    </div>
  );
}
