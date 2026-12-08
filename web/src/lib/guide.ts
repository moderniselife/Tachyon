/** Layout math for the guide grid: time to pixels, clipping, and what to render. */

export const PX_PER_MIN = 6;
export const ROW_H = 64;
export const CHANNEL_W = 180;
export const HEADER_H = 40;
export const MIN_CELL_W = 3;

const MIN = 60_000;

export interface TimedProgramme {
  start: string;
  stop: string;
}

export interface Cell<P extends TimedProgramme = TimedProgramme> {
  p: P;
  left: number;
  width: number;
  /** Started before the window: show a "continues" edge. */
  clippedStart: boolean;
  clippedEnd: boolean;
}

export const floorToStep = (ms: number, stepMin = 30): number => Math.floor(ms / (stepMin * MIN)) * stepMin * MIN;

export const timeToX = (ms: number, startMs: number, pxPerMin = PX_PER_MIN): number => ((ms - startMs) / MIN) * pxPerMin;
export const xToTime = (x: number, startMs: number, pxPerMin = PX_PER_MIN): number => startMs + (x / pxPerMin) * MIN;
export const gridWidth = (startMs: number, endMs: number, pxPerMin = PX_PER_MIN): number => timeToX(endMs, startMs, pxPerMin);

/** Where "now" is inside the window, or null when it is outside. */
export function nowOffset(nowMs: number, startMs: number, endMs: number, pxPerMin = PX_PER_MIN): number | null {
  return nowMs >= startMs && nowMs <= endMs ? timeToX(nowMs, startMs, pxPerMin) : null;
}

/** Programmes of one channel (sorted by start) as cells clipped to [startMs, endMs). */
export function layoutRow<P extends TimedProgramme>(programmes: P[], startMs: number, endMs: number, pxPerMin = PX_PER_MIN): Cell<P>[] {
  const out: Cell<P>[] = [];
  for (const p of programmes) {
    const s = Date.parse(p.start);
    const e = Date.parse(p.stop);
    if (!(e > s) || e <= startMs || s >= endMs) continue;
    const cs = Math.max(s, startMs);
    const ce = Math.min(e, endMs);
    const left = timeToX(cs, startMs, pxPerMin);
    const width = Math.max(MIN_CELL_W, timeToX(ce, startMs, pxPerMin) - left);
    out.push({ p, left, width, clippedStart: s < startMs, clippedEnd: e > endMs });
  }
  return out;
}

/** The cells that intersect the horizontal viewport (plus overscan). Cells are sorted by left. */
export function visibleCells<P extends TimedProgramme>(cells: Cell<P>[], scrollLeft: number, viewportW: number, overscan = 600): Cell<P>[] {
  const from = scrollLeft - overscan;
  const to = scrollLeft + viewportW + overscan;
  // first cell whose right edge reaches `from`
  let lo = 0;
  let hi = cells.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (cells[mid].left + cells[mid].width < from) lo = mid + 1;
    else hi = mid;
  }
  const out: Cell<P>[] = [];
  for (let i = lo; i < cells.length && cells[i].left <= to; i++) out.push(cells[i]);
  return out;
}

/** Rows to render for a vertical viewport: [first, lastExclusive). */
export function visibleRows(scrollTop: number, viewportH: number, total: number, rowH = ROW_H, overscan = 3): [number, number] {
  const first = Math.min(total, Math.max(0, Math.floor(scrollTop / rowH) - overscan));
  const last = Math.min(total, Math.ceil((scrollTop + viewportH) / rowH) + overscan);
  return [first, Math.max(first, last)];
}

export interface Tick {
  ms: number;
  x: number;
  major: boolean;
}

/** Time header ticks every `stepMin` minutes; hours are major. */
export function timeTicks(startMs: number, endMs: number, stepMin = 30, pxPerMin = PX_PER_MIN): Tick[] {
  const out: Tick[] = [];
  for (let t = floorToStep(startMs, stepMin); t < endMs; t += stepMin * MIN) {
    if (t < startMs) continue;
    out.push({ ms: t, x: timeToX(t, startMs, pxPerMin), major: new Date(t).getMinutes() === 0 });
  }
  return out;
}

/** Fraction (0..1) of a programme that has aired at `nowMs`. */
export function progressAt(p: TimedProgramme, nowMs: number): number {
  const s = Date.parse(p.start);
  const e = Date.parse(p.stop);
  return e > s ? Math.min(1, Math.max(0, (nowMs - s) / (e - s))) : 0;
}

/** Scroll position that puts `ms` a little inside the left edge. */
export const scrollForTime = (ms: number, startMs: number, lead = 30 * PX_PER_MIN, pxPerMin = PX_PER_MIN): number => Math.max(0, timeToX(ms, startMs, pxPerMin) - lead);
