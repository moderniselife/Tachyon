import { useWatchlistItems } from '../api/hooks';
import { PosterCard, PosterSkeleton } from '../components/Cards';
import { usePageTitle } from '../lib/usePageTitle';

export default function Watchlist() {
  const { data, isLoading, isError } = useWatchlistItems();
  usePageTitle('Watchlist');
  return (
    <div className="library">
      <header className="lib-head"><div className="lib-title"><h1>Watchlist</h1>{data && <span>{data.items.length} titles</span>}</div></header>
      <div className="grid" aria-busy={isLoading}>
        {isLoading && Array.from({ length: 12 }, (_, i) => <PosterSkeleton key={i} caption />)}
        {data?.items.map((t) => <PosterCard key={t.id} item={t} caption />)}
      </div>
      {data && data.items.length === 0 && <p className="empty">Nothing here yet. Use the + button on any title to save it for later.</p>}
      {isError && <p className="empty" role="alert">Couldn't load your watchlist.</p>}
    </div>
  );
}
