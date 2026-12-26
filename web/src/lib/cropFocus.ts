import { useCallback, useEffect, useRef, useState, type CSSProperties } from 'react';

/** A point on a picture, 0..1 from the left and top (the server's `art.backdropFocus`). */
export interface FocusPoint {
  x: number;
  y: number;
}

/** One axis: the `object-position` percentage that puts `focus` in the middle of the window
 *  showing `visible` (0..1) of the picture, as far as the picture's edges allow. */
function axis(focus: number, visible: number): number {
  if (visible >= 1) return 50;
  const offset = Math.min(Math.max(focus - visible / 2, 0), 1 - visible);
  return (offset / (1 - visible)) * 100;
}

/**
 * The `object-position` (in percent) for a picture of `imageAspect` (width / height) shown with
 * `object-fit: cover` in a box of `boxAspect`, keeping `focus` as near the middle as the edges
 * allow. A taller box than the picture crops the sides, a wider one the top and bottom.
 * (CSS `50% 50%` centres the picture, not a point on it, hence the arithmetic.)
 */
export function cropPosition(focus: FocusPoint, imageAspect: number, boxAspect: number): FocusPoint {
  if (!(imageAspect > 0) || !(boxAspect > 0)) return { x: 50, y: 50 };
  const fx = Math.min(Math.max(focus.x, 0), 1);
  const fy = Math.min(Math.max(focus.y, 0), 1);
  if (boxAspect < imageAspect) return { x: axis(fx, boxAspect / imageAspect), y: 50 };
  return { x: 50, y: axis(fy, imageAspect / boxAspect) };
}

/**
 * Put on an `<img>` that fills its box with `object-fit: cover`: `ref`, `onLoad` and `style`.
 * Without a focus (older servers, art not looked at yet) `style` is undefined and the
 * stylesheet's own position stays.
 */
export function useCropFocus(focus: FocusPoint | undefined) {
  const ref = useRef<HTMLImageElement | null>(null);
  const [position, setPosition] = useState<string>();
  const fx = focus?.x;
  const fy = focus?.y;
  const update = useCallback(() => {
    const el = ref.current;
    if (fx == null || fy == null || !el || !el.naturalWidth || !el.clientWidth || !el.clientHeight) {
      setPosition(undefined);
      return;
    }
    const p = cropPosition({ x: fx, y: fy }, el.naturalWidth / el.naturalHeight, el.clientWidth / el.clientHeight);
    setPosition(`${p.x.toFixed(1)}% ${p.y === 50 ? 'center' : `${p.y.toFixed(1)}%`}`);
  }, [fx, fy]);
  useEffect(() => {
    update();
    const el = ref.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, [update]);
  const style: CSSProperties | undefined = position ? { objectPosition: position } : undefined;
  return { ref, onLoad: update, style };
}
