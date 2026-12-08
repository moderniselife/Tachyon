import { useNavigate, useParams } from 'react-router-dom';
import { createQueue, usePlaylist, usePlaylistActions } from '../api/hooks';
import { isEpisode } from '../api/types';
import { Art } from '../components/Art';
import { IconPlay, IconShuffle } from '../components/Icons';
import { fmtDuration } from '../lib/format';
import { usePageTitle } from '../lib/usePageTitle';

/** The item ids with the entry at `from` moved to `to`. */
export function moved(ids: string[], from: number, to: number): string[] {
  if (to < 0 || to >= ids.length || from === to) return ids;
  const next = ids.slice();
  const [x] = next.splice(from, 1);
  next.splice(to, 0, x);
  return next;
}

export default function Playlist() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const { data: p, isError } = usePlaylist(id);
  const { reorder, removeItem, remove } = usePlaylistActions();
  usePageTitle(p?.name);
  const ids = p?.items.map((i) => i.itemId) ?? [];
  const play = async (shuffle: boolean, startItemId?: string) => {
    const q = await createQueue({ playlistId: id, shuffle, startItemId });
    const first = q.items[q.index];
    if (first) navigate(`/play/${first.id}?queue=${q.id}`, { state: { t0: performance.now() } });
  };
  if (isError) return <p className="empty" role="alert">Couldn't load this playlist.</p>;
  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title">
          <h1>{p?.name ?? ' '}</h1>
          {p && <span>{p.count} items{p.durationMs ? ` · ${fmtDuration(p.durationMs)}` : ''}</span>}
        </div>
        <div className="chips">
          <button type="button" className="btn btn-primary focusable" disabled={!p?.count} onClick={() => void play(false)}><IconPlay size={18} />Play all</button>
          <button type="button" className="btn focusable" disabled={!p?.count} onClick={() => void play(true)}><IconShuffle size={18} />Shuffle</button>
          <button type="button" className="btn focusable" onClick={() => remove.mutate(id, { onSuccess: () => navigate('/playlists') })}>Delete</button>
        </div>
      </header>
      <ol className="pl-list">
        {p?.items.map((it, i) => {
          const t = it.title;
          const ep = isEpisode(t) ? t : null;
          return (
            <li key={it.itemId} className="pl-item">
              <button type="button" className="pl-item-main focusable" onClick={() => void play(false, it.itemId)} aria-label={`Play from ${ep ? `${ep.showTitle} ${ep.code}` : t.title}`}>
                <Art art={t.art} variant="thumb" showTitle={false} className="pl-thumb" width={240} />
                <span className="pl-item-text">
                  <span className="ep-title">{ep ? `${ep.showTitle} · ${ep.code} · ${t.title}` : t.title}</span>
                  <span className="ep-code">{ep?.durationMs ? fmtDuration(ep.durationMs) : t.meta}</span>
                </span>
              </button>
              <div className="pl-item-actions">
                <button type="button" className="btn btn-icon focusable" aria-label="Move up" disabled={i === 0} onClick={() => reorder.mutate({ id, itemIds: moved(ids, i, i - 1) })}>↑</button>
                <button type="button" className="btn btn-icon focusable" aria-label="Move down" disabled={i === ids.length - 1} onClick={() => reorder.mutate({ id, itemIds: moved(ids, i, i + 1) })}>↓</button>
                <button type="button" className="btn btn-icon focusable" aria-label="Remove from playlist" onClick={() => removeItem.mutate({ id, itemId: it.itemId })}>×</button>
              </div>
            </li>
          );
        })}
      </ol>
      {p && p.items.length === 0 && <p className="empty">This playlist is empty. Add titles from their pages.</p>}
    </div>
  );
}
