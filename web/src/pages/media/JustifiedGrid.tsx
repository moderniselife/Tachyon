import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { mediaUrl } from '../../api/client';
import type { PhotoCard } from '../../api/types';
import { justify } from '../../lib/justified';
import { useSettings } from '../../lib/settings';

function Cell({ photo, width, height, onOpen }: { photo: PhotoCard; width: number; height: number; onOpen: () => void }) {
  const [loaded, setLoaded] = useState(false);
  // ask for the next size up so the image stays sharp on dense screens
  const src = mediaUrl(photo.thumb, width * (window.devicePixelRatio > 1 ? 2 : 1) > 330 ? 480 : 320);
  return (
    <button type="button" className="jcell focusable" style={{ width, height }} aria-label={`Open ${photo.name}`} onClick={onOpen}>
      {src && <img src={src} alt="" loading="lazy" decoding="async" className={loaded ? 'is-loaded' : ''} onLoad={() => setLoaded(true)} onError={() => setLoaded(false)} />}
    </button>
  );
}

/** Rows of photos scaled to fill the container exactly. `offset` is the index of items[0] in the full list. */
export function JustifiedGrid({ items, offset, onOpen }: { items: PhotoCard[]; offset: number; onOpen: (index: number) => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const { mode } = useSettings();
  const target = mode === 'tv' ? 260 : mode === 'mobile' ? 110 : 200;
  const gap = mode === 'mobile' ? 2 : 4;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setWidth(el.clientWidth);
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const rows = useMemo(() => justify(items, width, { target, gap }), [items, width, target, gap]);
  return (
    <div ref={ref} style={{ '--jgap': `${gap}px` } as React.CSSProperties}>
      {rows.map((row) => (
        <div className="jrow" key={row[0].index} style={{ gap }}>
          {row.map((p) => <Cell key={items[p.index].id} photo={items[p.index]} width={Math.floor(p.width)} height={Math.round(p.height)} onOpen={() => onOpen(offset + p.index)} />)}
        </div>
      ))}
    </div>
  );
}
