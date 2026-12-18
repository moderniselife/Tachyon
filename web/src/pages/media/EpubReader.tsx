import { useEffect, useRef, useState } from 'react';
import type { Book as EpubBook, NavItem, Rendition } from 'epubjs';
import { getToken, mediaUrl } from '../../api/client';
import { useSaveProgress } from '../../api/media';
import type { BookDetail } from '../../api/types';
import { IconBack, IconChevronLeft, IconChevronRight } from '../../components/Icons';
import { Menu } from '../../components/Menu';

const FONT_STEPS = [90, 100, 110, 125, 140, 160];

/** EPUB through epub.js (paginated). Position is the CFI, so it survives font and window changes. */
export default function EpubReader({ book, onClose }: { book: BookDetail; onClose: () => void }) {
  const host = useRef<HTMLDivElement>(null);
  const rendition = useRef<Rendition | null>(null);
  const epub = useRef<EpubBook | null>(null);
  const save = useSaveProgress(book.id);
  const saveRef = useRef(save.mutate);
  saveRef.current = save.mutate;
  const [state, setState] = useState<'loading' | 'ready' | 'error'>('loading');
  const [percent, setPercent] = useState(book.resume?.percent ?? 0);
  const [toc, setToc] = useState<NavItem[]>([]);
  const [dark, setDark] = useState(true);
  const [font, setFont] = useState(1);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    let cancelled = false;
    const url = mediaUrl(book.fileUrl);
    if (!url || !host.current) {
      setState('error');
      return;
    }
    (async () => {
      try {
        const [{ default: ePub }, res] = await Promise.all([import('epubjs'), fetch(url, { headers: { Authorization: `Bearer ${getToken() ?? ''}` } })]);
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const data = await res.arrayBuffer();
        if (cancelled || !host.current) return;
        const b = ePub(data);
        epub.current = b;
        const r = b.renderTo(host.current, { width: '100%', height: '100%', flow: 'paginated', spread: 'none', allowScriptedContent: false });
        rendition.current = r;
        r.themes.register('dark', { body: { background: '#14161d !important', color: '#e8eaf0 !important' }, 'a, a:link': { color: '#7c9cff !important' } });
        r.themes.register('light', { body: { background: '#f5f1e8 !important', color: '#1a1a1a !important' } });
        r.themes.select('dark');
        r.on('relocated', (loc: { start: { cfi: string; index: number; displayed: { page: number; total: number } }; atEnd?: boolean }) => {
          const spine = b.spine as unknown as { length: number };
          const frac = Math.min(1, (loc.start.index + loc.start.displayed.page / Math.max(1, loc.start.displayed.total)) / Math.max(1, spine.length));
          setPercent(frac);
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(() => saveRef.current({ position: loc.start.cfi, percent: frac, finished: !!loc.atEnd }), 1500);
        });
        r.on('keyup', (e: KeyboardEvent) => {
          if (e.key === 'ArrowRight') void r.next();
          if (e.key === 'ArrowLeft') void r.prev();
        });
        // the apps' built-in readers save `tachyon:<chapter>:<fraction>`, which epub.js cannot open
        const resume = book.resume && !book.resume.finished && book.resume.position.startsWith('epubcfi(') ? book.resume.position : undefined;
        await r.display(resume || undefined);
        void b.loaded.navigation.then((n) => { if (!cancelled) setToc(n.toc); });
        if (!cancelled) setState('ready');
      } catch (e) {
        console.error('epub', e);
        if (!cancelled) setState('error');
      }
    })();
    return () => {
      cancelled = true;
      window.clearTimeout(timer.current);
      rendition.current?.destroy();
      epub.current?.destroy();
      rendition.current = null;
      epub.current = null;
    };
  }, [book.id]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'ArrowRight' || e.key === 'PageDown') void rendition.current?.next();
      else if (e.key === 'ArrowLeft' || e.key === 'PageUp') void rendition.current?.prev();
      else if (e.key === 'Escape') onClose();
      else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  useEffect(() => {
    rendition.current?.themes.select(dark ? 'dark' : 'light');
  }, [dark, state]);
  useEffect(() => {
    rendition.current?.themes.fontSize(`${FONT_STEPS[font]}%`);
  }, [font, state]);

  return (
    <div className="reader">
      <div className="reader-bar">
        <button type="button" className="back-link focusable" onClick={onClose}><IconBack size={18} />Back</button>
        <span className="reader-title">{book.title}{book.author && <span>{book.author}</span>}</span>
        {toc.length > 0 && (
          <Menu
            heading="Contents" placement="bottom" className="menu-scroll"
            items={toc.map((t) => ({ key: t.id || t.href, label: t.label.trim(), onSelect: () => void rendition.current?.display(t.href) }))}
            button={({ props }) => <button type="button" className="btn focusable" {...props}>Contents</button>}
          />
        )}
        <button type="button" className="btn focusable" aria-label="Smaller text" disabled={font === 0} onClick={() => setFont((f) => Math.max(0, f - 1))}>A−</button>
        <button type="button" className="btn focusable" aria-label="Larger text" disabled={font === FONT_STEPS.length - 1} onClick={() => setFont((f) => Math.min(FONT_STEPS.length - 1, f + 1))}>A+</button>
        <button type="button" className="btn focusable" aria-pressed={!dark} onClick={() => setDark((d) => !d)}>{dark ? 'Light' : 'Dark'} page</button>
      </div>
      <div className="reader-body">
        <button type="button" className="reader-side reader-left focusable" aria-label="Previous page" onClick={() => void rendition.current?.prev()}><IconChevronLeft size={26} /></button>
        <div ref={host} className={`reader-epub ${dark ? 'is-dark' : ''}`} />
        <button type="button" className="reader-side reader-right focusable" aria-label="Next page" onClick={() => void rendition.current?.next()}><IconChevronRight size={26} /></button>
        {state === 'loading' && <div className="reader-msg">Opening book…</div>}
        {state === 'error' && <div className="reader-msg" role="alert">This book could not be opened.</div>}
      </div>
      <div className="reader-foot"><div className="pbar-lg" role="progressbar" aria-label="Progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(percent * 100)}><i style={{ width: `${percent * 100}%` }} /></div><span>{Math.round(percent * 100)}%</span></div>
    </div>
  );
}
