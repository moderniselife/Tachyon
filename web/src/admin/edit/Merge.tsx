import { useState } from 'react';
import { useSearch } from '../../api/hooks';
import { mediaUrl } from '../../api/client';
import { useMerge, type EditView } from '../edit';
import { Field, Modal, useConfirm, useDebounced } from '../ui';

/** Merge into...: find the title this one is a duplicate of; files, watch state and favourites move over. */
export function MergeDialog({ view, onClose, onMerged }: { view: EditView; onClose: () => void; onMerged: (intoId: string) => void }) {
  const [q, setQ] = useState(view.title);
  const dq = useDebounced(q, 300);
  const search = useSearch(dq.trim());
  const merge = useMerge(view.id);
  const confirm = useConfirm();
  const items = (search.data?.items ?? []).filter((t) => t.kind === view.kind && t.id !== view.id);

  const pick = async (id: string, title: string, year: number | null) => {
    const ok = await confirm({
      title: 'Merge these titles?',
      body: <>“{view.title}” will be folded into “{title}”{year ? ` (${year})` : ''}: its files, watch history, favourites and watchlist entries move there, and “{view.title}” disappears. {title}&rsquo;s own details are kept.</>,
      confirmLabel: 'Merge',
      danger: true,
    });
    if (ok) merge.mutate(id, { onSuccess: (r) => onMerged(r.id) });
  };

  return (
    <Modal title={`Merge “${view.title}” into...`} onClose={onClose} wide footer={<button type="button" className="btn focusable" onClick={onClose}>Cancel</button>}>
      <Field label={view.kind === 'show' ? 'Find the show it duplicates' : 'Find the film it duplicates'}>
        <input className="ad-input focusable" value={q} onChange={(e) => setQ(e.target.value)} autoFocus />
      </Field>
      {search.isFetching && items.length === 0 && <p className="ad-hint" role="status">Searching...</p>}
      {!search.isFetching && dq.trim() && items.length === 0 && <p className="ad-hint ed-note">No other {view.kind === 'show' ? 'shows' : 'movies'} match that.</p>}
      {items.length > 0 && (
        <ul className="ed-results" aria-label="Titles to merge into">
          {items.map((t) => (
            <li key={t.id}>
              <button type="button" className="ed-result focusable" disabled={merge.isPending} onClick={() => void pick(t.id, t.title, t.year)}>
                {t.art.poster ? <img src={mediaUrl(t.art.poster, 120) ?? ''} alt="" loading="lazy" /> : <span className="ed-noposter" aria-hidden="true">{t.title.slice(0, 1)}</span>}
                <span className="ed-result-text"><strong>{t.title}</strong><span className="ad-muted">{t.year ?? 'year unknown'}{t.meta ? ` · ${t.meta}` : ''}</span></span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </Modal>
  );
}
