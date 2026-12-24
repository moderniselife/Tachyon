import { useEffect, useState } from 'react';
import type { TitleCard } from '../api/types';
import { PosterCard } from './Cards';

/**
 * Search matches that sit in a category this profile hid: not results, but not lost either. Folded away
 * at the very bottom of the results until the person opens it. `resetKey` folds it again for a new search.
 */
export function HiddenResults({ items, resetKey }: { items: TitleCard[]; resetKey: string }) {
  const [open, setOpen] = useState(false);
  useEffect(() => setOpen(false), [resetKey]);
  if (items.length === 0) return null;
  return (
    <section className="search-hidden" aria-label="Hidden by you">
      <button type="button" className="chip focusable" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        Hidden by you ({items.length}) {open ? '▴' : '▾'}
      </button>
      {open && (
        <>
          <p className="search-note">These match your search, but sit in a category you hid.</p>
          <div className="grid">{items.map((t) => <PosterCard key={t.id} item={t} caption pill="play" />)}</div>
        </>
      )}
    </section>
  );
}
