import { toggled, useHideList, useSetHiddenCategories, type HideRow } from '../api/categories';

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

/** Settings > Hide categories: titles in a picked category leave Home, Films, Shows and Search for this profile. */
export function HideCategories({ profileName }: { profileName?: string }) {
  const list = useHideList();
  const save = useSetHiddenCategories();
  const rows = list.data?.categories ?? [];
  const hidden = rows.filter((r) => r.hidden).map((r) => r.id);
  return (
    <section className="set-section" aria-labelledby="set-hide">
      <h2 id="set-hide">Hide categories</h2>
      <p className="set-hint">Anything in a category you pick here stays out of Home, Movies, Shows and Search for {profileName ?? 'this profile'}. Other profiles aren&apos;t affected, and you can bring a category back any time.</p>
      {list.isError && <p className="set-note" role="alert">Couldn&apos;t load the categories.</p>}
      {groupRows(rows).map((g) => (
        <div key={g.name} className="hide-group" role="group" aria-label={g.name}>
          <h3>{g.name}</h3>
          <div className="chips">
            {g.rows.map((r) => (
              <button
                key={r.id}
                type="button"
                className={`chip focusable ${r.hidden ? 'is-on' : ''}`}
                aria-pressed={r.hidden}
                disabled={save.isPending}
                onClick={() => save.mutate(toggled(hidden, r.id))}
              >
                {r.name}
              </button>
            ))}
          </div>
        </div>
      ))}
      {hidden.length > 0 && (
        <button type="button" className="btn focusable" disabled={save.isPending} onClick={() => save.mutate([])}>Show everything again</button>
      )}
      {save.isError && <p className="set-note" role="alert">Couldn&apos;t save that. Try again.</p>}
    </section>
  );
}
