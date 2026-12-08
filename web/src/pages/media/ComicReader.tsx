import { useCallback, useEffect, useRef, useState } from 'react';
import { mediaUrl } from '../../api/client';
import { useSaveProgress } from '../../api/media';
import type { BookDetail } from '../../api/types';
import { IconBack } from '../../components/Icons';

type Fit = 'page' | 'width';

/** Comic reader: one page image at a time (two in spread mode), keyboard and click-zone page flipping. */
export default function ComicReader({ book, onClose }: { book: BookDetail; onClose: () => void }) {
  const pages = book.pages ?? 0;
  const start = Number(book.resume && !book.resume.finished ? book.resume.position : 0);
  const [page, setPage] = useState(Number.isFinite(start) ? Math.min(Math.max(0, start), Math.max(0, pages - 1)) : 0);
  const [rtl, setRtl] = useState(false);
  const [spread, setSpread] = useState(false);
  const [fit, setFit] = useState<Fit>('page');
  const save = useSaveProgress(book.id);
  const saveRef = useRef(save.mutate);
  saveRef.current = save.mutate;
  const stage = useRef<HTMLDivElement>(null);
  const step = spread ? 2 : 1;

  const src = useCallback((n: number) => (n >= 0 && n < pages ? mediaUrl(`/api/v1/books/${book.id}/pages/${n}?w=1600`) : null), [book.id, pages]);
  const go = useCallback((to: number) => setPage(Math.min(Math.max(0, pages - 1), Math.max(0, to))), [pages]);
  const forward = useCallback(() => go(page + step), [go, page, step]);
  const back = useCallback(() => go(page - step), [go, page, step]);

  // preload what comes next
  useEffect(() => {
    for (const n of [page + step, page + step + 1, page - 1]) {
      const u = src(n);
      if (u) new Image().src = u;
    }
    stage.current?.scrollTo({ top: 0 });
  }, [page, step, src]);

  // remember the page (debounced)
  useEffect(() => {
    if (pages === 0) return;
    const t = window.setTimeout(() => {
      const last = Math.min(pages - 1, page + (spread ? 1 : 0));
      saveRef.current({ position: String(page), percent: (last + 1) / pages, finished: last >= pages - 1 });
    }, 1200);
    return () => window.clearTimeout(t);
  }, [page, pages, spread]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const next = rtl ? 'ArrowLeft' : 'ArrowRight';
      const prev = rtl ? 'ArrowRight' : 'ArrowLeft';
      if (e.key === next || e.key === 'PageDown' || e.key === ' ') forward();
      else if (e.key === prev || e.key === 'PageUp') back();
      else if (e.key === 'Home') go(0);
      else if (e.key === 'End') go(pages - 1);
      else if (e.key === 'Escape') onClose();
      else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [rtl, forward, back, go, pages, onClose]);

  const second = spread ? src(page + 1) : null;
  const first = src(page);
  const pair = rtl && second ? [second, first] : [first, second];
  return (
    <div className="reader">
      <div className="reader-bar">
        <button type="button" className="back-link focusable" onClick={onClose}><IconBack size={18} />Back</button>
        <span className="reader-title">{book.title}<span>{pages ? `Page ${page + 1}${spread && page + 1 < pages ? `–${page + 2}` : ''} of ${pages}` : ''}</span></span>
        <button type="button" className="btn focusable" aria-pressed={spread} onClick={() => setSpread((s) => !s)}>Two pages</button>
        <button type="button" className="btn focusable" aria-pressed={rtl} onClick={() => setRtl((r) => !r)}>Right to left</button>
        <button type="button" className="btn focusable" aria-pressed={fit === 'width'} onClick={() => setFit((f) => (f === 'page' ? 'width' : 'page'))}>Fit width</button>
      </div>
      <div className="reader-body">
        {pages === 0 ? (
          <div className="reader-msg">This comic has no readable pages.</div>
        ) : (
          <div ref={stage} className={`comic-stage ${spread ? 'is-spread' : ''} ${fit === 'width' ? 'is-width' : ''}`}>
            {pair.map((u, i) => u && <img key={`${u}-${i}`} src={u} alt={`Page ${page + 1}`} draggable={false} />)}
          </div>
        )}
        <button type="button" className="comic-zone comic-zone-l focusable" aria-label={rtl ? 'Next page' : 'Previous page'} onClick={rtl ? forward : back} />
        <button type="button" className="comic-zone comic-zone-r focusable" aria-label={rtl ? 'Previous page' : 'Next page'} onClick={rtl ? back : forward} />
      </div>
      <div className="reader-foot">
        <div className="pbar-lg" role="progressbar" aria-label="Progress" aria-valuemin={0} aria-valuemax={pages} aria-valuenow={page + 1}><i style={{ width: `${pages ? ((page + 1) / pages) * 100 : 0}%` }} /></div>
        <input type="range" className="mp-range focusable" style={{ maxWidth: 280 }} aria-label="Page" min={1} max={Math.max(1, pages)} value={page + 1} onChange={(e) => go(Number(e.target.value) - 1)} />
      </div>
    </div>
  );
}
