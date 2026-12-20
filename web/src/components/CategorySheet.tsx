import { useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { categoryHref, useCategories, useTreeLevel, useTreeSearch, type CategoryKind, type CategoryRef, type TreeNode } from '../api/categories';
import { IconChevronRight, IconClose, IconSearch } from './Icons';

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

/** Where a drilled-into level is: the group or category ids and names from the top. */
export interface Crumb {
  id: string;
  name: string;
}

/**
 * Every way into the library, grouped (Genres, Moods, Made in, How long you have, Collections, Topics, Decades), with a
 * box that finds a category at any level. A category with a › has sub-categories under it (and those have more, four
 * levels down). A bottom sheet on phones, a panel elsewhere.
 *
 * On Home a category opens its page. With `onToggle` (Films, Shows and Search) it is ticked instead, several at once, and
 * ticking a parent includes everything under it.
 */
export function CategorySheet({
  onClose,
  kind: startKind = 'all',
  selected,
  onToggle,
}: {
  onClose: () => void;
  kind?: CategoryKind;
  selected?: string[];
  onToggle?: (id: string) => void;
}) {
  const [kind, setKind] = useState<CategoryKind>(startKind);
  const [find, setFind] = useState('');
  const [trail, setTrail] = useState<Crumb[]>([]);
  const here = trail.length ? trail[trail.length - 1] : null;
  const pick = onToggle !== undefined;
  const top = useCategories(kind);
  const level = useTreeLevel(here?.id ?? null, kind);
  const searching = find.trim().length >= 2;
  const found = useTreeSearch(find, kind);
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

  const open = (c: Crumb) => {
    setFind('');
    setTrail((t) => [...t, c]);
  };
  const goTo = (depth: number) => setTrail((t) => t.slice(0, depth));

  const chip = (c: TreeNode | CategoryRef, withPath = false) => {
    const on = selected?.includes(c.id) ?? false;
    const label = (
      <>
        {withPath && 'path' in c && c.path && c.path.length > 0 && <span className="cat-path">{c.path.join(' › ')} › </span>}
        {c.name}
        <span className="cat-count" aria-label={`, ${c.count} titles`}>{shortCount(c.count)}</span>
      </>
    );
    return (
      <span key={c.id} className="cat-item">
        {pick ? (
          <button type="button" className={`cat-chip focusable ${on ? 'is-on' : ''}`} aria-pressed={on} onClick={() => onToggle(c.id)}>{label}</button>
        ) : (
          <Link to={`${categoryHref(c.id)}${kind === 'all' ? '' : `?kind=${kind}`}`} className="cat-chip focusable" onClick={onClose}>{label}</Link>
        )}
        {c.hasChildren && (
          <button type="button" className="cat-more focusable" aria-label={`Sub-categories of ${c.name}`} onClick={() => open({ id: c.id, name: c.name })}>
            <IconChevronRight size={16} />
          </button>
        )}
      </span>
    );
  };

  const items = useMemo(() => level.data?.pages.flatMap((p) => p.items) ?? [], [level.data]);
  const parent = level.data?.pages[0]?.parent;
  const loading = searching ? found.isLoading : here ? level.isLoading : top.isLoading;
  const failed = searching ? found.isError : here ? level.isError : top.isError;
  return (
    <div className="cat-scrim" role="presentation" onClick={onClose}>
      <section className="cat-sheet" role="dialog" aria-modal="true" aria-labelledby="cat-title" onClick={(e) => e.stopPropagation()}>
        <span className="cat-grip" aria-hidden="true" />
        <div className="cat-top">
          <div className="cat-head">
            <h2 id="cat-title">Categories</h2>
            {pick && <button type="button" className="cat-done focusable" onClick={onClose}>Done</button>}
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
          {here && !searching && (
            <nav className="cat-crumbs" aria-label="Where you are">
              <button type="button" className="focusable" onClick={() => goTo(0)}>All categories</button>
              {trail.map((c, i) => (
                <span key={c.id}>
                  <IconChevronRight size={12} />
                  <button type="button" className="focusable" aria-current={i === trail.length - 1 ? 'page' : undefined} onClick={() => goTo(i + 1)}>{c.name}</button>
                </span>
              ))}
            </nav>
          )}
        </div>
        <div className="cat-groups">
          {loading && <p className="cat-note">Loading…</p>}
          {failed && <p className="cat-note" role="alert">Couldn’t load the categories. Check the server is online and try again.</p>}
          {searching ? (
            <>
              {!loading && !failed && (found.data?.items.length ?? 0) === 0 && <p className="cat-note">No category matches “{find}”.</p>}
              <div className="cat-chips">{(found.data?.items ?? []).map((c) => chip(c, true))}</div>
            </>
          ) : here ? (
            <>
              {parent && (
                <div className="cat-chips">
                  {chip({ id: here.id, name: `All of ${here.name}`, count: parent.count ?? 0 })}
                </div>
              )}
              {!level.isLoading && !failed && items.length === 0 && <p className="cat-note">Nothing narrower than this yet.</p>}
              <div className="cat-chips">{items.map((c) => chip(c))}</div>
              {level.hasNextPage && (
                <button type="button" className="cat-showmore focusable" disabled={level.isFetchingNextPage} onClick={() => void level.fetchNextPage()}>Show more</button>
              )}
            </>
          ) : (
            <>
              {!top.isLoading && !top.isError && (top.data?.groups.length ?? 0) === 0 && <p className="cat-note">Nothing here yet.</p>}
              {(top.data?.groups ?? []).map((g) => (
                <section key={g.id} className="cat-group" aria-labelledby={`cat-g-${g.id}`}>
                  <h3 id={`cat-g-${g.id}`}>
                    {g.name}
                    {(g.id === 'topics' || g.id === 'decades') && (
                      <button type="button" className="cat-seeall focusable" onClick={() => open({ id: g.id, name: g.name })}>See all</button>
                    )}
                  </h3>
                  <div className="cat-chips">{g.items.map((c) => chip(c))}</div>
                </section>
              ))}
            </>
          )}
        </div>
      </section>
    </div>
  );
}
