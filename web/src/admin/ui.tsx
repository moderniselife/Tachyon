import { createContext, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { IconClose } from '../components/Icons';
import { Skel } from '../components/Skeleton';
import { ApiError } from '../api/client';
import { pct, type Tone } from './format';
import type { SortState } from './sort';

// ---- layout -------------------------------------------------------------------------------

export function PageHeader({ title, subtitle, actions }: { title: string; subtitle?: ReactNode; actions?: ReactNode }) {
  return (
    <header className="ad-head">
      <div>
        <h1>{title}</h1>
        {subtitle && <p className="ad-sub">{subtitle}</p>}
      </div>
      {actions && <div className="ad-head-actions">{actions}</div>}
    </header>
  );
}

export function Card({ title, actions, children, className = '', pad = true, id }: { title?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string; pad?: boolean; id?: string }) {
  const hid = useId();
  return (
    <section className={`ad-card ${className}`} aria-labelledby={title ? hid : undefined} id={id}>
      {(title || actions) && (
        <div className="ad-card-head">
          {title && <h2 id={hid}>{title}</h2>}
          {actions && <div className="ad-card-actions">{actions}</div>}
        </div>
      )}
      <div className={pad ? 'ad-card-body' : 'ad-card-body ad-flush'}>{children}</div>
    </section>
  );
}

export function Stat({ label, value, hint, tone }: { label: string; value: ReactNode; hint?: ReactNode; tone?: Tone }) {
  return (
    <div className={`ad-stat ${tone ? `is-${tone}` : ''}`}>
      <span className="ad-stat-label">{label}</span>
      <strong className="ad-stat-value">{value}</strong>
      {hint && <span className="ad-stat-hint">{hint}</span>}
    </div>
  );
}

export function Meter({ value, label, text, tone }: { value: number; label: string; text?: ReactNode; tone?: Tone }) {
  const v = Math.max(0, Math.min(100, value));
  const auto: Tone = tone ?? (v >= 90 ? 'bad' : v >= 75 ? 'warn' : 'accent');
  return (
    <div className="ad-meter-row">
      <div className="ad-meter-top"><span>{label}</span><span>{text}</span></div>
      <div className={`ad-meter is-${auto}`} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(v)}><i style={{ width: `${v}%` }} /></div>
    </div>
  );
}

export function Pill({ tone = 'muted', children, title }: { tone?: Tone; children: ReactNode; title?: string }) {
  return <span className={`ad-pill is-${tone}`} title={title}>{children}</span>;
}

export function Dot({ tone }: { tone: Tone }) {
  return <i className={`ad-dot is-${tone}`} aria-hidden="true" />;
}

export function Empty({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return <div className="ad-empty"><p>{children}</p>{action}</div>;
}

export function Loading({ rows = 4 }: { rows?: number }) {
  return (
    <div className="ad-loading" aria-busy="true" aria-label="Loading">
      {Array.from({ length: rows }, (_, i) => <Skel key={i} style={{ height: 22, width: `${92 - i * 11}%` }} />)}
    </div>
  );
}

export function ErrorBox({ error, retry }: { error: unknown; retry?: () => void }) {
  const forbidden = error instanceof ApiError && error.status === 403;
  return (
    <div className="ad-error" role="alert">
      <p>{forbidden ? 'Your account is not an admin on this server.' : error instanceof Error ? error.message : 'Could not load this.'}</p>
      {retry && !forbidden && <button type="button" className="btn btn-sm focusable" onClick={retry}>Try again</button>}
    </div>
  );
}

/** Shows loading and error states, then the data. */
export function Async<T>({ q, children, rows }: { q: { data: T | undefined; error: unknown; isPending: boolean; refetch: () => unknown }; children: (data: T) => ReactNode; rows?: number }) {
  if (q.data !== undefined) return <>{children(q.data)}</>;
  if (q.error) return <ErrorBox error={q.error} retry={() => void q.refetch()} />;
  return <Loading rows={rows} />;
}

// ---- tables -------------------------------------------------------------------------------

export interface Column<T> {
  key: string;
  header: ReactNode;
  cell: (row: T) => ReactNode;
  sortable?: boolean;
  align?: 'right';
  /** Label shown beside the value when the table stacks on a phone. */
  label?: string;
  className?: string;
}

export function DataTable<T>({ columns, rows, rowKey, sort, onSort, caption, empty }: {
  columns: Column<T>[];
  rows: readonly T[];
  rowKey: (row: T) => string;
  sort?: SortState | null;
  onSort?: (key: string) => void;
  caption: string;
  empty?: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const wrap = useAsList(columns.length, ref);
  const bare = !rows.length && !!empty;
  if (bare) return <div ref={ref}>{empty}</div>;
  const sortable = onSort ? columns.filter((c) => c.sortable) : [];
  return (
    <div className={wrap} ref={ref}>
      {/* As a list the column headings are gone, so sorting has its own control. */}
      {sortable.length > 0 && rows.length > 1 && (
        <div className="ad-sort-phone">
          <select className="ad-input" aria-label={`Sort ${caption}`} value={sort?.key ?? ''} onChange={(e) => onSort!(e.target.value)}>
            {!sort && <option value="" disabled>Sort by</option>}
            {sortable.map((c) => <option key={c.key} value={c.key}>Sort by {(c.label ?? String(c.header)).toLowerCase()}</option>)}
          </select>
          {sort && <button type="button" className="icon-btn focusable" aria-label={sort.dir === 'asc' ? 'Smallest or A first. Reverse' : 'Largest or newest first. Reverse'} onClick={() => onSort!(sort.key)}><span aria-hidden="true">{sort.dir === 'asc' ? '↑' : '↓'}</span></button>}
        </div>
      )}
      <table className="ad-table">
        <caption className="sr-only">{caption}</caption>
        <thead>
          <tr>
            {columns.map((c) => {
              const active = sort?.key === c.key;
              return (
                <th key={c.key} scope="col" className={`${c.align === 'right' ? 'is-r' : ''} ${c.className ?? ''}`} aria-sort={active ? (sort!.dir === 'asc' ? 'ascending' : 'descending') : c.sortable ? 'none' : undefined}>
                  {c.sortable && onSort ? (
                    <button type="button" className="ad-th-btn focusable" onClick={() => onSort(c.key)}>
                      {c.header}
                      <span className="ad-sort" aria-hidden="true">{active ? (sort!.dir === 'asc' ? '▲' : '▼') : '↕'}</span>
                    </button>
                  ) : (
                    c.header
                  )}
                </th>
              );
            })}
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={rowKey(r)}>
              {columns.map((c) => (
                <td key={c.key} data-label={c.label ?? (typeof c.header === 'string' ? c.header : '')} className={`${c.align === 'right' ? 'is-r' : ''} ${c.className ?? ''}`}>{c.cell(r)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Whether a table is too narrow for its columns and should show as a list. It goes by the space it has, not the screen: a sidebar or a side column can leave less. */
function useAsList(columns: number, ref: React.RefObject<HTMLDivElement>): string {
  const [list, setList] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setList(el.clientWidth > 0 && el.clientWidth < (columns > 6 ? 860 : 620));
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [columns, ref]);
  return list ? 'ad-table-wrap is-list' : 'ad-table-wrap';
}

/** For tables written out by hand: gives every cell its column's name, which the list layout shows beside the value. */
export function TableWrap({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const wrap = useAsList(5, ref);
  useLayoutEffect(() => {
    for (const table of ref.current?.querySelectorAll('table') ?? []) {
      const names = [...table.querySelectorAll('thead th')].map((th) => (th.querySelector('.sr-only') ? '' : (th.textContent ?? '').trim()));
      for (const row of table.querySelectorAll('tbody tr')) [...row.children].forEach((cell, i) => cell.setAttribute('data-label', names[i] ?? ''));
    }
  });
  return <div className={wrap} ref={ref}>{children}</div>;
}

// ---- forms --------------------------------------------------------------------------------

export function Field({ label, hint, error, children }: { label: string; hint?: ReactNode; error?: string | null; children: ReactNode }) {
  return (
    <label className={`ad-field ${error ? 'has-error' : ''}`}>
      <span className="ad-label">{label}</span>
      {children}
      {hint && !error && <span className="ad-hint">{hint}</span>}
      {error && <span className="ad-err" role="alert">{error}</span>}
    </label>
  );
}

export function Fieldset({ legend, hint, error, children }: { legend: string; hint?: ReactNode; error?: string | null; children: ReactNode }) {
  return (
    <fieldset className={`ad-fieldset ${error ? 'has-error' : ''}`}>
      <legend>{legend}</legend>
      {children}
      {hint && !error && <span className="ad-hint">{hint}</span>}
      {error && <span className="ad-err" role="alert">{error}</span>}
    </fieldset>
  );
}

export function Check({ checked, onChange, children, disabled }: { checked: boolean; onChange: (v: boolean) => void; children: ReactNode; disabled?: boolean }) {
  return (
    <label className={`ad-check ${disabled ? 'is-disabled' : ''}`}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>{children}</span>
    </label>
  );
}

export function Toggle({ checked, onChange, label, description, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; description?: string; disabled?: boolean }) {
  const id = useId();
  return (
    <div className="ad-toggle-row">
      <div>
        <span id={id} className="ad-label">{label}</span>
        {description && <span className="ad-hint">{description}</span>}
      </div>
      <button type="button" role="switch" aria-checked={checked} aria-labelledby={id} className={`ad-switch focusable ${checked ? 'is-on' : ''}`} disabled={disabled} onClick={() => onChange(!checked)}><i /></button>
    </div>
  );
}

// ---- dialogs ------------------------------------------------------------------------------

export function Modal({ title, onClose, children, footer, onSubmit, wide, side }: { title: string; onClose: () => void; children: ReactNode; footer?: ReactNode; onSubmit?: (e: FormEvent) => void; wide?: boolean; /** A panel down the right side, for editing one thing while its list stays in view. */ side?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const d = ref.current;
    if (d && !d.open && typeof d.showModal === 'function') d.showModal();
    return () => {
      if (d?.open) d.close();
    };
  }, []);
  const inner = (
    <>
      <div className="ad-modal-body">{children}</div>
      {footer && <footer className="ad-modal-foot">{footer}</footer>}
    </>
  );
  return (
    <dialog
      ref={ref}
      className={`ad-modal ${side ? 'is-side' : wide ? 'is-wide' : ''}`}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onMouseDown={(e) => {
        if (e.target === ref.current) onClose();
      }}
    >
      <div className="ad-modal-card">
        <header className="ad-modal-head">
          <h2 id={id}>{title}</h2>
          <button type="button" className="icon-btn focusable" aria-label="Close" onClick={onClose}><IconClose size={20} /></button>
        </header>
        {onSubmit ? <form onSubmit={onSubmit} noValidate>{inner}</form> : inner}
      </div>
    </dialog>
  );
}

export interface ConfirmOptions {
  title: string;
  body?: ReactNode;
  confirmLabel?: string;
  danger?: boolean;
}

const ConfirmCtx = createContext<((o: ConfirmOptions) => Promise<boolean>) | null>(null);

export function ConfirmProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<{ opts: ConfirmOptions; resolve: (ok: boolean) => void } | null>(null);
  const confirm = useCallback((opts: ConfirmOptions) => new Promise<boolean>((resolve) => setState({ opts, resolve })), []);
  const answer = (ok: boolean) => {
    state?.resolve(ok);
    setState(null);
  };
  return (
    <ConfirmCtx.Provider value={confirm}>
      {children}
      {state && (
        <Modal
          title={state.opts.title}
          onClose={() => answer(false)}
          footer={
            <>
              <button type="button" className="btn focusable" onClick={() => answer(false)} autoFocus>Cancel</button>
              <button type="button" className={`btn focusable ${state.opts.danger ? 'btn-danger' : 'btn-primary'}`} onClick={() => answer(true)}>{state.opts.confirmLabel ?? 'Confirm'}</button>
            </>
          }
        >
          {state.opts.body && <div className="ad-confirm-body">{state.opts.body}</div>}
        </Modal>
      )}
    </ConfirmCtx.Provider>
  );
}

export function useConfirm(): (o: ConfirmOptions) => Promise<boolean> {
  const v = useContext(ConfirmCtx);
  if (!v) throw new Error('ConfirmProvider missing');
  return v;
}

// ---- small hooks --------------------------------------------------------------------------

export function useDebounced<T>(value: T, ms = 250): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const t = window.setTimeout(() => setV(value), ms);
    return () => window.clearTimeout(t);
  }, [value, ms]);
  return v;
}

/** Width of an element in px, kept current with a ResizeObserver. */
export function useWidth<T extends HTMLElement>(): [React.RefObject<T>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    setW(el.clientWidth);
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => setW(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}

/** A ticking "now" so relative times and progress stay fresh between polls. */
export function useNow(everyMs = 1000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), everyMs);
    return () => window.clearInterval(t);
  }, [everyMs]);
  return now;
}

export function useCopy(): (text: string, ok: () => void, fail: () => void) => void {
  return useMemo(
    () => (text, ok, fail) => {
      const nav = navigator.clipboard;
      if (!nav) return fail();
      nav.writeText(text).then(ok, fail);
    },
    [],
  );
}

export function PercentBar({ value, tone = 'accent', label }: { value: number; tone?: Tone; label: string }) {
  return (
    <div className={`ad-bar is-${tone}`} role="img" aria-label={`${label}: ${Math.round(value)}%`}>
      <i style={{ width: `${Math.max(0, Math.min(100, value))}%` }} />
    </div>
  );
}

export { pct };
