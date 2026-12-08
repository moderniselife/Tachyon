import { useNavigate, useParams } from 'react-router-dom';
import { mediaUrl } from '../api/client';
import { createQueue, useCollection, useCollectionTitles } from '../api/hooks';
import { PosterCard, PosterSkeleton } from '../components/Cards';
import { IconPlay, IconShuffle } from '../components/Icons';
import { usePageTitle } from '../lib/usePageTitle';

export default function Collection() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const { data: c } = useCollection(id);
  const q = useCollectionTitles(id);
  usePageTitle(c?.name);
  const items = q.data?.pages.flatMap((p) => p.items) ?? [];
  const play = async (shuffle: boolean) => {
    const queue = await createQueue({ collectionId: id, shuffle });
    const first = queue.items[queue.index];
    if (first) navigate(`/play/${first.id}?queue=${queue.id}`, { state: { t0: performance.now() } });
  };
  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title">
          <h1>{c?.name ?? ' '}</h1>
          {c && <span>{c.count} {c.count === 1 ? 'title' : 'titles'}</span>}
        </div>
        <div className="chips">
          <button type="button" className="btn btn-primary focusable" onClick={() => void play(false)} disabled={!c?.count}><IconPlay size={18} />Play all</button>
          <button type="button" className="btn focusable" onClick={() => void play(true)} disabled={!c?.count}><IconShuffle size={18} />Shuffle</button>
        </div>
      </header>
      {c?.description && <p className="tp-overview">{c.description}</p>}
      <div className="grid" aria-busy={q.isLoading}>
        {q.isLoading && Array.from({ length: 12 }, (_, i) => <PosterSkeleton key={i} caption />)}
        {items.map((t) => <PosterCard key={t.id} item={t} caption />)}
      </div>
      {c?.missing && c.missing.length > 0 && (
        <section aria-labelledby="missing-films">
          <h2 id="missing-films" className="row-title">Not in your library</h2>
          <ul className="credit-list">
            {c.missing.map((f) => (
              <li key={f.tmdbId} className="credit-row">
                {f.poster ? <img src={mediaUrl(f.poster, 160) ?? ''} alt="" loading="lazy" className="credit-poster" /> : <span className="credit-poster credit-poster-empty" aria-hidden="true" />}
                <span className="credit-title">{f.title}</span>
                <span className="credit-sub">{f.year ?? 'Unreleased'}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {q.hasNextPage && <button type="button" className="btn focusable more-btn" onClick={() => void q.fetchNextPage()}>Show more</button>}
      {q.isError && <p className="empty" role="alert">Couldn't load this collection.</p>}
    </div>
  );
}
