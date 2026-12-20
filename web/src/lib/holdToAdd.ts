/**
 * Press and hold on a poster (touch only): the "+" on it (add to watchlist, or Request) is pressed
 * once, deliberately, and nothing else happens.
 *
 * Without this a phone browser answers a long press on a poster, which is a link, with its own
 * menu (open in a new tab, copy the link), and dismissing that menu could land a tap on the "+"
 * under the finger. So here: the browser's menu and image drag are off on posters, a hold that is
 * not a quick add is swallowed whole (no click after it), and a click that follows a hold or a
 * context menu within a moment is dropped. A plain tap is untouched.
 */
export const HOLD_MS = 500;
const MOVE_PX = 10;
/** How long after a hold or a context menu a click is still taken to be its tail. */
const TAIL_MS = 900;
/** A context menu this soon after a finger went down is the finger's. */
const TOUCH_WINDOW_MS = 4000;

/** The control a hold presses on a card, or null (already added, busy, a label only). */
export function quickAddTarget(card: Element): HTMLButtonElement | null {
  const mark = card.querySelector<HTMLButtonElement>('button.mark-btn');
  if (mark) return mark.getAttribute('aria-pressed') === 'true' ? null : mark;
  const pill = card.querySelector<HTMLButtonElement>('button.poster-pill.is-request.is-button');
  return pill && !pill.disabled ? pill : null;
}

export function installHoldToAdd(doc: Document = document, now: () => number = () => Date.now()): () => void {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let start: { x: number; y: number } | null = null;
  let held = false;
  let tailUntil = 0;
  let pressing = false;
  let lastTouch = -Infinity;

  const cardOf = (t: EventTarget | null) => (t instanceof Element ? t.closest('.card-poster') : null);
  const clear = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    start = null;
  };

  const down = (e: PointerEvent) => {
    if (e.pointerType !== 'touch' || !cardOf(e.target)) return;
    held = false;
    lastTouch = now();
    clear();
    start = { x: e.clientX, y: e.clientY };
    const card = cardOf(e.target)!;
    timer = setTimeout(() => {
      timer = null;
      held = true;
      tailUntil = now() + TAIL_MS;
      const target = quickAddTarget(card);
      if (target) {
        pressing = true;
        try {
          target.click();
        } finally {
          pressing = false;
        }
        navigator.vibrate?.(15);
      }
    }, HOLD_MS);
  };
  const move = (e: PointerEvent) => {
    if (start && Math.hypot(e.clientX - start.x, e.clientY - start.y) > MOVE_PX) clear();
  };
  const up = () => {
    clear();
    if (held) tailUntil = now() + TAIL_MS;
  };
  const menu = (e: Event) => {
    if (!cardOf(e.target)) return;
    // A touch hold (a finger went down on a poster a moment ago) never gets the browser's menu;
    // a mouse right-click keeps it.
    if (now() - lastTouch < TOUCH_WINDOW_MS) {
      e.preventDefault();
      tailUntil = now() + TAIL_MS;
    }
  };
  const click = (e: MouseEvent) => {
    if (pressing || !cardOf(e.target) || now() > tailUntil) return;
    e.preventDefault();
    e.stopPropagation();
  };
  const drag = (e: Event) => {
    if (cardOf(e.target)) e.preventDefault();
  };

  doc.addEventListener('pointerdown', down, true);
  doc.addEventListener('pointermove', move, true);
  doc.addEventListener('pointerup', up, true);
  doc.addEventListener('pointercancel', up, true);
  doc.addEventListener('contextmenu', menu, true);
  doc.addEventListener('click', click, true);
  doc.addEventListener('dragstart', drag, true);
  return () => {
    clear();
    doc.removeEventListener('pointerdown', down, true);
    doc.removeEventListener('pointermove', move, true);
    doc.removeEventListener('pointerup', up, true);
    doc.removeEventListener('pointercancel', up, true);
    doc.removeEventListener('contextmenu', menu, true);
    doc.removeEventListener('click', click, true);
    doc.removeEventListener('dragstart', drag, true);
  };
}
