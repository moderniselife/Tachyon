import { useSearchParams } from 'react-router-dom';
import { useWatchlistItems } from '../api/hooks';
import { PosterCard, PosterSkeleton } from '../components/Cards';
import { usePageTitle } from '../lib/usePageTitle';

const TABS = [
  { value: 'all', label: 'All' },
  { value: 'movie', label: 'Movies' },
  { value: 'show', label: 'Shows' },
] as const;

export default function Watchlist() {
  const [params, setParams] = useSearchParams();
  const kind = TABS.find((t) => t.value === params.get('kind'))?.value ?? 'all';
  const { data, isLoading, isError } = useWatchlistItems(kind === 'all' ? undefined : kind);
  usePageTitle('Watchlist');
  return (
    <div className="library">
      <header className="lib-head"><div className="lib-title"><h1>Watchlist</h1>{data && <span>{data.items.length} titles</span>}</div>
        <div className="chips" role="group" aria-label="Show">
          {TABS.map((t) => (
            <button key={t.value} type="button" className={`chip focusable ${t.value === kind ? 'is-on' : ''}`} aria-pressed={t.value === kind} onClick={() => setParams(t.value === 'all' ? {} : { kind: t.value }, { replace: true })}>{t.label}</button>
          ))}
        </div>
      </header>
      <div className="grid" aria-busy={isLoading}>
        {isLoading && Array.from({ length: 12 }, (_, i) => <PosterSkeleton key={i} caption />)}
        {data?.items.map((t) => <PosterCard key={t.id} item={t} caption />)}
      </div>
      {data && data.items.length === 0 && <p className="empty">{kind === 'all' ? 'Nothing here yet. Use the + button on any title to save it for later.' : `No ${kind === 'movie' ? 'movies' : 'shows'} on your list yet.`}</p>}
      {isError && <p className="empty" role="alert">Couldn't load your watchlist.</p>}
    </div>
  );
}
