import { useState } from 'react';
import { toggled, useHideList, useSetHiddenCategories, useTreeLevel, type HideRow, type TreeNode } from '../api/categories';
import { IconChevronRight } from './Icons';

/** Group the categories a profile may hide, in the order the server sent them. */
export function groupRows(rows: HideRow[]): { name: string; rows: HideRow[] }[] {
  const out: { name: string; rows: HideRow[] }[] = [];
  for (const r of rows) {
    const g = out.find((x) => x.name === r.group);
    if (g) g.rows.push(r);
    else out.push({ name: r.group, rows: [r] });
  }
  return out;
}

/** Sub-categories of a hideable category, a level at a time: hide any of them, or go deeper. */
function Drill({ root, busy, onToggle }: { root: HideRow; busy: boolean; onToggle: (id: string) => void }) {
  const [trail, setTrail] = useState<{ id: string; name: string }[]>([{ id: root.id, name: root.name }]);
  const here = trail[trail.length - 1];
  const level = useTreeLevel(here.id, 'all');
  const items: TreeNode[] = level.data?.pages.flatMap((p) => p.items) ?? [];
  return (
    <div className="hide-drill" role="group" aria-label={`Inside ${root.name}`}>
      <nav className="cat-crumbs" aria-label="Where you are">
        {trail.map((c, i) => (
          <span key={c.id}>
            {i > 0 && <IconChevronRight size={12} />}
            <button type="button" className="focusable" aria-current={i === trail.length - 1 ? 'page' : undefined} onClick={() => setTrail(trail.slice(0, i + 1))}>{c.name}</button>
          </span>
        ))}
      </nav>
      {level.isLoading && <p className="set-note">Loading…</p>}
      {!level.isLoading && items.length === 0 && <p className="set-note">Nothing narrower than this.</p>}
      <div className="chips">
        {items.map((n) => (
          <span key={n.id} className="cat-item">
            <button
              type="button"
              className={`chip focusable ${n.hidden || n.hiddenAbove ? 'is-on' : ''}`}
              aria-pressed={n.hidden || n.hiddenAbove}
              disabled={busy || n.hiddenAbove}
              title={n.hiddenAbove ? 'Hidden because a category above it is hidden' : undefined}
              onClick={() => onToggle(n.id)}
            >
              {n.name}
            </button>
            {n.hasChildren && (
              <button type="button" className="cat-more focusable" aria-label={`Sub-categories of ${n.name}`} onClick={() => setTrail([...trail, { id: n.id, name: n.name }])}>
                <IconChevronRight size={16} />
              </button>
            )}
          </span>
        ))}
      </div>
      {level.hasNextPage && <button type="button" className="cat-showmore focusable" onClick={() => void level.fetchNextPage()}>Show more</button>}
    </div>
  );
}

/** Settings > Hide categories: titles in a picked category (at any level) leave Home, Films, Shows and Search for this profile. */
export function HideCategories({ profileName }: { profileName?: string }) {
  const list = useHideList();
  const save = useSetHiddenCategories();
  const [open, setOpen] = useState<string | null>(null);
  const rows = list.data?.categories ?? [];
  const hidden = rows.filter((r) => r.hidden).map((r) => r.id);
  return (
    <section className="set-section" aria-labelledby="set-hide">
      <h2 id="set-hide">Hide categories</h2>
      <p className="set-hint">Anything in a category you pick here stays out of Home, Movies, Shows and Search for {profileName ?? 'this profile'}. Open a category with › to hide just part of it, like one topic inside Thrillers. Other profiles aren&apos;t affected, and you can bring a category back any time.</p>
      {list.isError && <p className="set-note" role="alert">Couldn&apos;t load the categories.</p>}
      {groupRows(rows).map((g) => (
        <div key={g.name} className="hide-group" role="group" aria-label={g.name}>
          <h3>{g.name}</h3>
          <div className="chips">
            {g.rows.map((r) => (
              <span key={r.id} className="cat-item">
                <button
                  type="button"
                  className={`chip focusable ${r.hidden ? 'is-on' : ''}`}
                  aria-pressed={r.hidden}
                  disabled={save.isPending}
                  onClick={() => save.mutate(toggled(hidden, r.id))}
                >
                  {r.name}
                </button>
                {g.name !== 'Narrower' && (
                  <button type="button" className="cat-more focusable" aria-label={`Sub-categories of ${r.name}`} aria-expanded={open === r.id} onClick={() => setOpen(open === r.id ? null : r.id)}>
                    <IconChevronRight size={16} />
                  </button>
                )}
              </span>
            ))}
          </div>
          {g.rows.filter((r) => r.id === open).map((r) => (
            <Drill key={r.id} root={r} busy={save.isPending} onToggle={(id) => save.mutate(toggled(hidden, id))} />
          ))}
        </div>
      ))}
      {hidden.length > 0 && (
        <button type="button" className="btn focusable" disabled={save.isPending} onClick={() => save.mutate([])}>Show everything again</button>
      )}
      {save.isError && <p className="set-note" role="alert">Couldn&apos;t save that. Try again.</p>}
    </section>
  );
}
