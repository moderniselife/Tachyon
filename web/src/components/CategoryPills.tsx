import { pillsOf, toggled, useCategories, type CategoryKind } from '../api/categories';

/** The ids in `?cat=action,british`. */
export function parseCats(value: string | null): string[] {
  return (value ?? '').split(',').map((x) => x.trim()).filter(Boolean);
}

/**
 * Category pills for the Films, Shows and Search screens: genres, moods and where a title is from,
 * several at once (a title has to be in all of them). The ones picked come first.
 */
export function CategoryPills({ kind, selected, onChange }: { kind: CategoryKind; selected: string[]; onChange: (ids: string[]) => void }) {
  const { data } = useCategories(kind);
  const all = pillsOf(data?.groups);
  // keep a picked pill even when the list hasn't loaded or has moved on
  const picked = selected.map((id) => all.find((c) => c.id === id) ?? { id, name: id, count: 0 });
  const rest = all.filter((c) => !selected.includes(c.id));
  const pills = [...picked, ...rest];
  if (pills.length === 0) return null;
  return (
    <div className="chips cat-pills" role="group" aria-label="Categories">
      {selected.length > 0 && (
        <button type="button" className="chip focusable" onClick={() => onChange([])}>Clear</button>
      )}
      {pills.map((c) => {
        const on = selected.includes(c.id);
        return (
          <button key={c.id} type="button" className={`chip focusable ${on ? 'is-on' : ''}`} aria-pressed={on} onClick={() => onChange(toggled(selected, c.id))}>
            {c.name}
          </button>
        );
      })}
    </div>
  );
}
