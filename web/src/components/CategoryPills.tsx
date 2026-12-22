import { useState } from 'react';
import { toggled, useCategoryNames, type CategoryKind, type CategoryMatch } from '../api/categories';
import { CategorySheet } from './CategorySheet';
import { IconChevronDown, IconClose } from './Icons';

/** `?match=any`: anything else is the default, all. */
export function parseMatch(value: string | null): CategoryMatch {
  return value === 'any' ? 'any' : 'all';
}

/** The ids in `?cat=action,british`. */
export function parseCats(value: string | null): string[] {
  return (value ?? '').split(',').map((x) => x.trim()).filter(Boolean);
}

/**
 * Categories on the Films, Shows and Search screens: the same sheet Home has (drill into sub-categories, find one at any
 * level), opened from a button, with what is picked shown as chips you can take off. Several at once: "Match all" (a title
 * has to be in every one: the default) or "Match any" (in at least one), and a picked parent includes everything under it.
 */
export function CategoryPicker({ kind, selected, onChange, match = 'all', onMatch }: { kind: CategoryKind; selected: string[]; onChange: (ids: string[]) => void; match?: CategoryMatch; onMatch?: (m: CategoryMatch) => void }) {
  const [open, setOpen] = useState(false);
  const names = useCategoryNames(selected);
  return (
    <div className="cat-picker" role="group" aria-label="Categories">
      <button type="button" className="chip focusable" aria-haspopup="dialog" onClick={() => setOpen(true)}>
        Categories{selected.length > 0 ? ` (${selected.length})` : ''}
        <IconChevronDown size={14} />
      </button>
      {selected.map((id) => (
        <button key={id} type="button" className="chip focusable is-on" aria-label={`Remove ${names[id] ?? id}`} onClick={() => onChange(selected.filter((x) => x !== id))}>
          {names[id] ?? id}
          <IconClose size={12} />
        </button>
      ))}
      {selected.length > 1 && onMatch && (
        <div className="chips" role="group" aria-label="How the categories combine">
          {(['all', 'any'] as const).map((m) => (
            <button key={m} type="button" className={`chip focusable ${match === m ? 'is-on' : ''}`} aria-pressed={match === m} onClick={() => onMatch(m)}>
              {m === 'all' ? 'Match all' : 'Match any'}
            </button>
          ))}
        </div>
      )}
      {selected.length > 1 && (
        <button type="button" className="chip focusable" onClick={() => onChange([])}>Clear</button>
      )}
      {open && <CategorySheet kind={kind} selected={selected} onToggle={(id) => onChange(toggled(selected, id))} onClose={() => setOpen(false)} />}
    </div>
  );
}
