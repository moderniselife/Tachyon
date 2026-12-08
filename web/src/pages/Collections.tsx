import { Link } from 'react-router-dom';
import { useCollections } from '../api/hooks';
import type { CollectionSummary } from '../api/types';
import { Art } from '../components/Art';
import { usePageTitle } from '../lib/usePageTitle';

export function CollectionTile({ c }: { c: CollectionSummary }) {
  const art = c.art[0];
  return (
    <Link to={`/collections/${c.id}`} className="coll-tile focusable" aria-label={`${c.name}, ${c.count} titles`}>
      <div className="coll-stack" aria-hidden="true">
        {c.art.slice(0, 3).map((a, i) => (
          <Art key={i} art={a} variant="poster" showTitle={false} className={`coll-poster coll-poster-${i}`} width={240} />
        ))}
        {!art && <div className="coll-poster coll-poster-0" />}
      </div>
      <span className="card-name">{c.name}</span>
      <span className="card-sub">{c.count} {c.count === 1 ? 'title' : 'titles'}{c.kind === 'tmdb' ? ' · TMDB' : ''}</span>
    </Link>
  );
}

export default function Collections() {
  const { data, isError, isLoading } = useCollections();
  usePageTitle('Collections');
  return (
    <div className="library">
      <header className="lib-head"><div className="lib-title"><h1>Collections</h1></div></header>
      {isError && <p className="empty" role="alert">Couldn't load collections.</p>}
      <div className="coll-grid" aria-busy={isLoading}>
        {data?.map((c) => <CollectionTile key={c.id} c={c} />)}
      </div>
      {data && data.length === 0 && <p className="empty">No collections yet. An admin can create them under Server admin, Collections.</p>}
    </div>
  );
}
