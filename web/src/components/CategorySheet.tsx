import { useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { categoryHref, useCategories, type CategoryKind } from '../api/categories';
import { IconClose, IconSearch } from './Icons';

const KINDS: { id: CategoryKind; label: string }[] = [
  { id: 'all', label: 'Everything' },
  { id: 'shows', label: 'Shows' },
  { id: 'movies', label: 'Movies' },
];

/** Counts the sheet shows small beside a name: "1.2K" for 1,234. */
export function shortCount(n: number): string {
  if (n < 1000) return String(n);
  const k = n / 1000;
  return `${k >= 10 ? Math.round(k) : Math.round(k * 10) / 10}K`;
}

/** Every way into the library, grouped (Genres, Moods, Made in, How long you have, Collections),
 *  with a box to find one. A bottom sheet on phones, a panel elsewhere. */
export function CategorySheet({ onClose, kind: startKind = 'all' }: { onClose: () => void; kind?: CategoryKind }) {
  const [kind, setKind] = useState<CategoryKind>(startKind);
  const [find, setFind] = useState('');
  const { data, isLoading, isError } = useCategories(kind);
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    closeRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    document.documentElement.classList.add('no-scroll');
    return () => {
      window.removeEventListener('keydown', onKey);
      document.documentElement.classList.remove('no-scroll');
      previous?.focus();
    };
  }, [onClose]);
  const groups = useMemo(() => {
    const q = find.trim().toLowerCase();
    return (data?.groups ?? [])
      .map((g) => ({ ...g, items: q ? g.items.filter((c) => c.name.toLowerCase().includes(q)) : g.items }))
      .filter((g) => g.items.length > 0);
  }, [data, find]);
  return (
    <div className="cat-scrim" role="presentation" onClick={onClose}>
      <section className="cat-sheet" role="dialog" aria-modal="true" aria-labelledby="cat-title" onClick={(e) => e.stopPropagation()}>
        <span className="cat-grip" aria-hidden="true" />
        <div className="cat-top">
          <div className="cat-head">
            <h2 id="cat-title">Categories</h2>
            <button ref={closeRef} type="button" className="cat-close focusable" aria-label="Close" onClick={onClose}><IconClose size={20} /></button>
          </div>
          <label className="cat-find">
            <IconSearch size={18} />
            <span className="sr-only">Find a category</span>
            <input type="search" className="focusable" placeholder="Find a category: heist, '90s, Korean…" value={find} onChange={(e) => setFind(e.target.value)} />
          </label>
          <div className="cat-kinds" role="group" aria-label="Show categories for">
            {KINDS.map((k) => (
              <button key={k.id} type="button" className="focusable" aria-pressed={kind === k.id} onClick={() => setKind(k.id)}>{k.label}</button>
            ))}
          </div>
        </div>
        <div className="cat-groups">
          {isLoading && <p className="cat-note">Loading…</p>}
          {isError && <p className="cat-note" role="alert">Couldn’t load the categories. Check the server is online and try again.</p>}
          {!isLoading && !isError && groups.length === 0 && <p className="cat-note">{find ? `No category matches “${find}”.` : 'Nothing here yet.'}</p>}
          {groups.map((g) => (
            <section key={g.id} className="cat-group" aria-labelledby={`cat-g-${g.id}`}>
              <h3 id={`cat-g-${g.id}`}>{g.name}</h3>
              <div className="cat-chips">
                {g.items.map((c) => (
                  <Link key={c.id} to={`${categoryHref(c.id)}${kind === 'all' ? '' : `?kind=${kind}`}`} className="cat-chip focusable" onClick={onClose}>
                    {c.name}
                    {g.id !== 'moods' && <span className="cat-count" aria-label={`, ${c.count} titles`}>{shortCount(c.count)}</span>}
                  </Link>
                ))}
              </div>
            </section>
          ))}
        </div>
      </section>
    </div>
  );
}
