// Justified photo rows (the Google Photos look): every row is scaled to exactly the container width,
// the last row keeps the target height. Pure so it can be tested without a DOM.

export interface Box {
  width: number | null | undefined;
  height: number | null | undefined;
}

export interface Placed {
  index: number;
  width: number;
  height: number;
}

export interface JustifyOptions {
  /** Preferred row height in px. */
  target: number;
  gap: number;
  /** Aspect ratios are clamped to this range so panoramas and slivers don't wreck a row. */
  minRatio?: number;
  maxRatio?: number;
}

export function ratioOf(b: Box, min = 0.4, max = 3): number {
  if (!b.width || !b.height || b.width <= 0 || b.height <= 0) return 1.5;
  return Math.min(max, Math.max(min, b.width / b.height));
}

/** Pack `boxes` into rows for a container `width` px wide. */
export function justify(boxes: Box[], width: number, opts: JustifyOptions): Placed[][] {
  const { target, gap } = opts;
  if (width <= 0 || boxes.length === 0) return [];
  const rows: Placed[][] = [];
  let cur: { index: number; ratio: number }[] = [];
  let sum = 0;
  const flush = (last: boolean) => {
    if (cur.length === 0) return;
    const inner = width - gap * (cur.length - 1);
    let h = inner / sum;
    // A short last row keeps the target height instead of stretching to fill.
    if (last && h > target) h = target;
    rows.push(cur.map((c) => ({ index: c.index, width: c.ratio * h, height: h })));
    cur = [];
    sum = 0;
  };
  boxes.forEach((b, index) => {
    const ratio = ratioOf(b, opts.minRatio, opts.maxRatio);
    cur.push({ index, ratio });
    sum += ratio;
    if (sum * target + gap * (cur.length - 1) >= width) flush(false);
  });
  flush(true);
  return rows;
}

/** "2024-05-17T10:00:00Z" -> "2024-05" in the viewer's local time zone. */
export function monthKey(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 7);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

export function monthLabel(key: string, locale = 'en-US'): string {
  const [y, m] = key.split('-').map(Number);
  if (!y || !m) return key;
  return new Date(y, m - 1, 1).toLocaleDateString(locale, { month: 'long', year: 'numeric' });
}

/** Group consecutive photos by month (the list is already newest-first or oldest-first). */
export function groupByMonth<T extends { takenAt: string }>(items: T[]): { key: string; items: T[] }[] {
  const out: { key: string; items: T[] }[] = [];
  for (const it of items) {
    const key = monthKey(it.takenAt);
    const last = out[out.length - 1];
    if (last && last.key === key) last.items.push(it);
    else out.push({ key, items: [it] });
  }
  return out;
}
