import { useEffect, useRef } from 'react';

/** Calls `more` when the returned element scrolls near the viewport. */
export function useInfiniteSentinel(hasNext: boolean, busy: boolean, more: () => void, dep?: unknown) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el || !hasNext) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && !busy) more();
      },
      { rootMargin: '900px 0px' },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [hasNext, busy, more, dep]);
  return ref;
}
