import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';

export interface MenuItem {
  key: string;
  label: ReactNode;
  hint?: string;
  selected?: boolean;
  href?: string;
  onSelect?: () => void;
  disabled?: boolean;
  /** A command rather than a choice: no radio dot, even in a radio menu. */
  action?: boolean;
}

interface Props {
  button: (p: { open: boolean; props: Record<string, unknown> }) => ReactNode;
  items: MenuItem[];
  heading?: string;
  placement?: 'bottom' | 'top';
  align?: 'start' | 'end';
  className?: string;
  radio?: boolean;
  footer?: ReactNode;
}

export function Menu({ button, items, heading, placement = 'bottom', align = 'end', className = '', radio = false, footer }: Props) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const id = useId();
  const navigate = useNavigate();

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('pointerdown', onDown);
    return () => document.removeEventListener('pointerdown', onDown);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const el = list.current?.querySelector<HTMLElement>('[aria-checked="true"], [role^="menuitem"]:not([disabled])');
    el?.focus();
  }, [open]);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) root.current?.querySelector<HTMLElement>('[data-menu-button]')?.focus();
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape' || e.key === 'Backspace') {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      e.stopPropagation();
      const els = Array.from(list.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([disabled])') ?? []);
      const i = els.indexOf(document.activeElement as HTMLElement);
      const n = e.key === 'ArrowDown' ? (i + 1) % els.length : (i - 1 + els.length) % els.length;
      els[n]?.focus();
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      e.stopPropagation();
      e.preventDefault();
    }
  };

  return (
    <div className={`menu ${className}`} ref={root} onKeyDown={open ? onKey : undefined}>
      {button({
        open,
        props: { 'data-menu-button': '', 'aria-haspopup': 'menu', 'aria-expanded': open, 'aria-controls': open ? id : undefined, onClick: () => setOpen((o) => !o) },
      })}
      {open && (
        <div id={id} ref={list} className={`menu-pop menu-${placement} menu-${align}`} role="menu" aria-label={heading} data-focus-trap>
          {heading && <div className="menu-heading" aria-hidden="true">{heading}</div>}
          {items.map((it) => (
            <button
              key={it.key}
              type="button"
              role={radio && !it.action ? 'menuitemradio' : 'menuitem'}
              aria-checked={radio && !it.action ? !!it.selected : undefined}
              disabled={it.disabled}
              className={`menu-item focusable ${it.selected ? 'is-selected' : ''}`}
              onClick={() => {
                close(true);
                if (it.href) navigate(it.href);
                it.onSelect?.();
              }}
            >
              <span className="menu-label">{it.label}</span>
              {it.hint && <span className="menu-hint">{it.hint}</span>}
              {radio && !it.action && <span className="menu-dot" aria-hidden="true" />}
            </button>
          ))}
          {footer}
        </div>
      )}
    </div>
  );
}
