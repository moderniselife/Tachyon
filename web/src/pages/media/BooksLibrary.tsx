import { useSearchParams } from 'react-router-dom';
import { useBooks, useContinueReading } from '../../api/media';
import type { Library } from '../../api/types';
import { Row } from '../../components/Cards';
import { BookPicks } from './Picks';
import { IconChevronDown } from '../../components/Icons';
import { Menu } from '../../components/Menu';
import { usePageTitle } from '../../lib/usePageTitle';
import { BookTile, SquareSkeleton } from './MediaCards';
import { useInfiniteSentinel } from './useInfiniteSentinel';
import { usePageState } from '../../lib/pageState';

const KINDS = [
  { value: '', label: 'All' },
  { value: 'ebook', label: 'Books' },
  { value: 'comic', label: 'Comics' },
  { value: 'audiobook', label: 'Audiobooks' },
];
const FILTERS = [
  { value: '', label: 'Any status' },
  { value: 'reading', label: 'In progress' },
  { value: 'unread', label: 'Unread' },
  { value: 'finished', label: 'Finished' },
];
const SORTS = [
  { value: 'title', label: 'Title' },
  { value: 'author', label: 'Author' },
  { value: 'series', label: 'Series' },
  { value: 'added', label: 'Recently added' },
  { value: 'recent', label: 'Recently read' },
];

export default function BooksLibrary({ lib }: { lib: Library }) {
  usePageTitle(lib.name);
  const [params, setParams] = useSearchParams();
  const kind = KINDS.find((k) => k.value === params.get('kind'))?.value ?? '';
  const filter = FILTERS.find((f) => f.value === params.get('filter'))?.value ?? '';
  const sort = SORTS.find((s) => s.value === params.get('sort'))?.value ?? 'title';
  const [q, setQ] = usePageState('q', '');
  const books = useBooks(lib.id, kind, filter, sort, q.trim());
  const cont = useContinueReading(lib.id);
  const sentinel = useInfiniteSentinel(!!books.hasNextPage, books.isFetchingNextPage, () => void books.fetchNextPage(), books.data);
  const items = books.data?.pages.flatMap((p) => p.items) ?? [];
  const setParam = (k: string, v: string, def: string) => {
    const next = new URLSearchParams(params);
    if (v === def) next.delete(k);
    else next.set(k, v);
    setParams(next, { replace: true });
  };
  const current = SORTS.find((s) => s.value === sort) ?? SORTS[0];
  const showContinue = !kind && !filter && !q && !!cont.data?.length;

  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title">
          <h1>{lib.name}</h1>
          <span>{lib.countLabel} books, comics and audiobooks</span>
        </div>
        <div className="chips" role="group" aria-label="Filter">
          {KINDS.map((k) => (
            <button key={k.value} type="button" className={`chip focusable ${k.value === kind ? 'is-on' : ''}`} aria-pressed={k.value === kind} onClick={() => setParam('kind', k.value, '')}>{k.label}</button>
          ))}
          <Menu
            radio heading="Status"
            items={FILTERS.map((f) => ({ key: f.value || 'any', label: f.label, selected: f.value === filter, onSelect: () => setParam('filter', f.value, '') }))}
            button={({ props }) => <button type="button" className="sort-btn focusable" {...props}><span>{FILTERS.find((f) => f.value === filter)?.label}</span><IconChevronDown size={16} /></button>}
          />
          <Menu
            radio heading="Sort by"
            items={SORTS.map((s) => ({ key: s.value, label: s.label, selected: s.value === sort, onSelect: () => setParam('sort', s.value, 'title') }))}
            button={({ props }) => <button type="button" className="sort-btn focusable" {...props}><span>Sort: {current.label}</span><IconChevronDown size={16} /></button>}
          />
          <div className="searchbox media-search">
            <label className="sr-only" htmlFor="book-search">Search books</label>
            <input id="book-search" type="search" placeholder="Search books" value={q} onChange={(e) => setQ(e.target.value)} autoComplete="off" />
          </div>
        </div>
      </header>

      {showContinue && (
        <Row title="Continue" id="continue-books" className="row-poster">
          {cont.data!.map((b) => <BookTile key={b.id} book={b} />)}
        </Row>
      )}
      {!kind && !filter && !q && <BookPicks library={lib.id} />}

      {books.isError ? (
        <div className="page-error" role="alert">
          <p>Couldn't load this library.</p>
          <button type="button" className="btn focusable" onClick={() => void books.refetch()}>Try again</button>
        </div>
      ) : (
        <div className="grid" style={showContinue ? { marginTop: 28 } : undefined} aria-busy={books.isLoading}>
          {books.isLoading && Array.from({ length: 18 }, (_, i) => <SquareSkeleton key={i} />)}
          {items.map((b) => <BookTile key={b.id} book={b} />)}
          {books.isFetchingNextPage && Array.from({ length: 6 }, (_, i) => <SquareSkeleton key={`n${i}`} />)}
        </div>
      )}
      {books.isSuccess && items.length === 0 && <p className="empty">Nothing matches.</p>}
      <div ref={sentinel} className="sentinel" aria-hidden="true" />
    </div>
  );
}
