import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { useCharts } from '../api/charts';
import { ChartRow } from '../components/Charts';
import { useCollections } from '../api/hooks';
import type { CollectionSummary } from '../api/types';
import { Art } from '../components/Art';
import { usePageTitle } from '../lib/usePageTitle';
import { usePageState } from '../lib/pageState';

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
  const [text, setText] = usePageState('text', '');
  const [q, setQ] = useState('');
  const [sort, setSort] = usePageState<'titles' | 'name'>('sort', 'titles');
  const [all, setAll] = usePageState('all', false);
  // search as you type, without a request per key
  useEffect(() => {
    const t = setTimeout(() => setQ(text.trim()), 250);
    return () => clearTimeout(t);
  }, [text]);
  const { data, isError, isLoading, isFetching } = useCollections({ q, sort, all });
  const charts = useCharts();
  usePageTitle('Collections');
  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title"><h1>Collections</h1>{data && <span>{data.length.toLocaleString()} {q ? 'found' : 'collections'}</span>}</div>
      </header>
      {!q && (charts.data?.charts ?? []).filter((c) => c.items.length > 0).map((c) => <ChartRow key={c.id} chart={c} />)}
      <div className="coll-tools">
        <input type="search" className="field focusable" placeholder="Find a collection: Marvel, Harry Potter, Pixar…" aria-label="Find a collection" value={text} onChange={(e) => setText(e.target.value)} />
        <div className="chips" role="group" aria-label="Sort">
          <button type="button" className={`chip focusable ${sort === 'titles' ? 'is-on' : ''}`} aria-pressed={sort === 'titles'} onClick={() => setSort('titles')}>Biggest first</button>
          <button type="button" className={`chip focusable ${sort === 'name' ? 'is-on' : ''}`} aria-pressed={sort === 'name'} onClick={() => setSort('name')}>A–Z</button>
          <button type="button" className={`chip focusable ${all ? 'is-on' : ''}`} aria-pressed={all} title="Franchises the library has only one film of" onClick={() => setAll((v) => !v)}>Include single films</button>
        </div>
      </div>
      {isError && <p className="empty" role="alert">Couldn't load collections.</p>}
      <div className="coll-grid" aria-busy={isLoading || isFetching}>
        {data?.map((c) => <CollectionTile key={c.id} c={c} />)}
      </div>
      {data && data.length === 0 && <p className="empty">{q ? `No collection called “${q}”.` : 'No collections yet. An admin can create them under Server admin, Collections.'}</p>}
    </div>
  );
}
