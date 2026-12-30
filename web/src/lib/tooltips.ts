/**
 * A small name popover for icon-only buttons and links, after the pointer rests on one for a moment (or the keyboard
 * focuses it). One listener for the whole app: it reads the button's own accessible name (`aria-label`, or `title`
 * when there is no visible text), so nothing has to be added to each button. Buttons that already show a word never get one.
 */
export const TOOLTIP_DELAY_MS = 300;

/** The name to show for this element, or null when it has visible text (or no name). */
export function tooltipName(el: Element): string | null {
  const name = (el.getAttribute('aria-label') ?? el.getAttribute('title') ?? el.getAttribute('data-tip-title') ?? '').trim();
  if (!name) return null;
  const visible = (el.textContent ?? '').replace(/\s+/g, '');
  if (visible.length > 0) return null;
  return name;
}

const TARGET = 'button, a[href], [role="button"], [role="tab"], [role="menuitem"]';

export function installTooltips(): () => void {
  if (typeof document === 'undefined') return () => {};
  let tip: HTMLDivElement | null = null;
  let timer: number | undefined;
  let owner: Element | null = null;
  const tv = () => document.documentElement.dataset.mode === 'tv';

  const hide = () => {
    window.clearTimeout(timer);
    tip?.remove();
    tip = null;
    if (owner) {
      const saved = owner.getAttribute('data-tip-title');
      if (saved !== null) {
        owner.setAttribute('title', saved);
        owner.removeAttribute('data-tip-title');
      }
    }
    owner = null;
  };

  const show = (el: Element, name: string) => {
    hide();
    owner = el;
    // our popover replaces the browser's own one, so the name is not drawn twice
    const title = el.getAttribute('title');
    if (title !== null) {
      el.setAttribute('data-tip-title', title);
      el.removeAttribute('title');
    }
    tip = document.createElement('div');
    tip.className = 'tooltip';
    tip.setAttribute('role', 'presentation');
    tip.textContent = name;
    // inside the fullscreen element when there is one: nothing else is drawn in fullscreen
    (document.fullscreenElement ?? document.body).appendChild(tip);
    const r = el.getBoundingClientRect();
    const t = tip.getBoundingClientRect();
    const margin = 8;
    let left = r.left + r.width / 2 - t.width / 2;
    left = Math.max(margin, Math.min(left, window.innerWidth - t.width - margin));
    let top = r.bottom + 8;
    if (top + t.height > window.innerHeight - margin) top = r.top - t.height - 8;
    tip.style.left = `${left}px`;
    tip.style.top = `${Math.max(margin, top)}px`;
  };

  const schedule = (el: Element, delay: number) => {
    const name = tooltipName(el);
    if (!name || tv()) return;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => show(el, name), delay);
  };

  const over = (e: MouseEvent) => {
    const el = (e.target as Element | null)?.closest?.(TARGET);
    if (!el || el === owner) return;
    hide();
    schedule(el, TOOLTIP_DELAY_MS);
  };
  const out = (e: MouseEvent) => {
    const el = (e.target as Element | null)?.closest?.(TARGET);
    if (el && !el.contains(e.relatedTarget as Node | null)) hide();
  };
  const focus = (e: FocusEvent) => {
    const t = e.target as HTMLElement | null;
    // only for keyboard focus, so a click doesn't leave one behind
    if (!t?.matches?.(':focus-visible')) return;
    const el = t.closest(TARGET);
    if (el) schedule(el, TOOLTIP_DELAY_MS);
  };
  const gone = () => hide();

  document.addEventListener('mouseover', over);
  document.addEventListener('mouseout', out);
  document.addEventListener('focusin', focus);
  document.addEventListener('focusout', gone);
  document.addEventListener('mousedown', gone);
  document.addEventListener('keydown', gone);
  document.addEventListener('scroll', gone, true);
  return () => {
    hide();
    document.removeEventListener('mouseover', over);
    document.removeEventListener('mouseout', out);
    document.removeEventListener('focusin', focus);
    document.removeEventListener('focusout', gone);
    document.removeEventListener('mousedown', gone);
    document.removeEventListener('keydown', gone);
    document.removeEventListener('scroll', gone, true);
  };
}
