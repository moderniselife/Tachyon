import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useSearch } from '../api/hooks';
import { PosterCard, PosterSkeleton } from '../components/Cards';
import { IconSearch } from '../components/Icons';
import { usePageTitle } from '../lib/usePageTitle';

export default function Search() {
  const [params, setParams] = useSearchParams();
  const urlQ = params.get('q') ?? '';
  const [value, setValue] = useState(urlQ);
  const [debounced, setDebounced] = useState(urlQ);
  usePageTitle(urlQ ? `Search: ${urlQ}` : 'Search');

  useEffect(() => setValue(urlQ), [urlQ]);
  useEffect(() => {
    const t = setTimeout(() => {
      setDebounced(value);
      if (value !== urlQ) setParams(value ? { q: value } : {}, { replace: true });
    }, 250);
    return () => clearTimeout(t);
  }, [value]); // eslint-disable-line react-hooks/exhaustive-deps

  const q = useSearch(debounced);
  const items = q.data?.items ?? [];
  const has = debounced.trim().length > 0;

  return (
    <div className="search-page">
      <form className="searchbox searchbox-page" role="search" onSubmit={(e) => e.preventDefault()}>
        <IconSearch size={20} />
        <label className="sr-only" htmlFor="page-search">Search titles</label>
        <input id="page-search" type="search" placeholder="Search shows, movies and anime" value={value} onChange={(e) => setValue(e.target.value)} autoComplete="off" autoFocus={!urlQ} />
      </form>
      <div aria-live="polite" className="search-status">
        {has && q.data && `${items.length} result${items.length === 1 ? '' : 's'} for “${debounced.trim()}”`}
      </div>
      {!has && <p className="empty">Type to search every library.</p>}
      {has && q.isError && <p className="empty" role="alert">Search failed. Check the connection and try again.</p>}
      <div className="grid" aria-busy={q.isFetching}>
        {has && !q.data && !q.isError && Array.from({ length: 12 }, (_, i) => <PosterSkeleton key={i} caption />)}
        {items.map((t) => <PosterCard key={t.id} item={t} caption />)}
      </div>
      {has && q.data && items.length === 0 && <p className="empty">No matches.</p>}
    </div>
  );
}
