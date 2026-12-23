import { useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import { useParams, useSearchParams } from 'react-router-dom';
import { useLibraries, useLibraryTitles } from '../api/hooks';
import { CategoryPicker, parseCats, parseMatch } from '../components/CategoryPills';
import type { Library as LibraryT, LibraryFilter, LibrarySort } from '../api/types';
import { PosterCard, PosterSkeleton } from '../components/Cards';
import { IconChevronDown } from '../components/Icons';
import { Menu } from '../components/Menu';
import { useTopbarSlot } from '../components/Shell';
import { usePageTitle } from '../lib/usePageTitle';
import CoursesLibrary from './media/CoursesLibrary';
import BooksLibrary from './media/BooksLibrary';
import MusicLibrary from './media/MusicLibrary';
import PhotosLibrary from './media/PhotosLibrary';
import { useSettings } from '../lib/settings';

const FILTERS: { value: LibraryFilter; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'unwatched', label: 'Unwatched' },
  { value: 'in-progress', label: 'In progress' },
  { value: 'binge-ready', label: 'Binge ready' },
  { value: 'returning', label: 'Returning' },
];
const SORTS: { value: LibrarySort; label: string }[] = [
  { value: 'added', label: 'Recently added' },
  { value: 'title', label: 'Title' },
  { value: 'year', label: 'Year' },
  { value: 'released', label: 'Release date' },
  { value: 'rating', label: 'Top rated' },
  { value: 'watched', label: 'Most watched' },
];

const NOUN: Record<LibraryT['kind'], string> = { movies: 'movies', shows: 'shows', anime: 'series', music: 'items', photos: 'photos', books: 'books', courses: 'courses', live: 'channels' };

function SortMenu({ value, onChange }: { value: LibrarySort; onChange: (v: LibrarySort) => void }) {
  const current = SORTS.find((s) => s.value === value) ?? SORTS[0];
  return (
    <Menu
      radio
      heading="Sort by"
      items={SORTS.map((s) => ({ key: s.value, label: s.label, selected: s.value === value, onSelect: () => onChange(s.value) }))}
      button={({ props }) => (
        <button type="button" className="sort-btn focusable" {...props}>
          <span>Sort: {current.label}</span>
          <IconChevronDown size={16} />
        </button>
      )}
    />
  );
}

function VideoLibrary() {
  const { id = '' } = useParams();
  const [params, setParams] = useSearchParams();
  const filter = (FILTERS.find((f) => f.value === params.get('filter'))?.value ?? 'all') as LibraryFilter;
  const sort = (SORTS.find((s) => s.value === params.get('sort'))?.value ?? 'title') as LibrarySort;
  const { data: libs } = useLibraries();
  const lib = libs?.find((l) => l.id === id);
  const { mode } = useSettings();
  const slot = useTopbarSlot();
  const cats = parseCats(params.get('cat'));
  const match = parseMatch(params.get('match'));
  const q = useLibraryTitles(id, filter, sort, cats, match);
  usePageTitle(lib?.name);

  const setParam = (k: string, v: string, def: string) => {
    const next = new URLSearchParams(params);
    if (v === def) next.delete(k);
    else next.set(k, v);
    setParams(next, { replace: true });
  };

  const sentinel = useRef<HTMLDivElement>(null);
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = q;
  useEffect(() => {
    const el = sentinel.current;
    if (!el || !hasNextPage) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && !isFetchingNextPage) void fetchNextPage();
      },
      { rootMargin: '900px 0px' },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [hasNextPage, isFetchingNextPage, fetchNextPage, q.data]);

  const items = q.data?.pages.flatMap((p) => p.items) ?? [];
  const sortMenu = <SortMenu value={sort} onChange={(v) => setParam('sort', v, 'title')} />;

  return (
    <div className="library">
      {mode === 'desktop' && slot && createPortal(sortMenu, slot)}
      <header className="lib-head">
        <div className="lib-title">
          {lib ? <h1>{lib.name}</h1> : <div className="skel lib-title-sk" />}
          {lib ? <span>{lib.countLabel} {NOUN[lib.kind]}</span> : <div className="skel skel-text" style={{ width: 120 }} />}
        </div>
        {/* Outside the chip row: that row scrolls sideways on phones, which hid the sort and clipped its menu. */}
        {mode !== 'desktop' && <div className="lib-sort">{sortMenu}</div>}
        <div className="chips" role="group" aria-label="Filter">
          {FILTERS.filter((f) => lib?.kind !== 'movies' || (f.value !== 'binge-ready' && f.value !== 'returning')).map((f) => (
            <button key={f.value} type="button" className={`chip focusable ${f.value === filter ? 'is-on' : ''}`} aria-pressed={f.value === filter} onClick={() => setParam('filter', f.value, 'all')}>
              {f.label}
            </button>
          ))}
        </div>
        <CategoryPicker kind={lib?.kind === 'movies' ? 'movies' : 'shows'} selected={cats} onChange={(ids) => setParam('cat', ids.join(','), '')} match={match} onMatch={(m) => setParam('match', m, 'all')} />
      </header>

      {q.isError ? (
        <div className="page-error" role="alert">
          <p>Couldn't load this library.</p>
          <button type="button" className="btn focusable" onClick={() => void q.refetch()}>Try again</button>
        </div>
      ) : (
        <div className="grid" aria-busy={q.isLoading}>
          {q.isLoading && Array.from({ length: 18 }, (_, i) => <PosterSkeleton key={i} caption />)}
          {items.map((t) => <PosterCard key={t.id} item={t} caption />)}
          {isFetchingNextPage && Array.from({ length: 6 }, (_, i) => <PosterSkeleton key={`n${i}`} caption />)}
        </div>
      )}
      {q.isSuccess && items.length === 0 && <p className="empty">Nothing matches this filter.</p>}
      <div ref={sentinel} className="sentinel" aria-hidden="true" />
    </div>
  );
}

/** Video libraries share one grid; music, photos and books each have their own page. */
export default function Library() {
  const { id = '' } = useParams();
  const { data: libs } = useLibraries();
  const lib = libs?.find((l) => l.id === id);
  if (lib?.kind === 'music') return <MusicLibrary lib={lib} />;
  if (lib?.kind === 'photos') return <PhotosLibrary lib={lib} />;
  if (lib?.kind === 'books') return <BooksLibrary lib={lib} />;
  if (lib?.kind === 'courses') return <CoursesLibrary lib={lib} />;
  return <VideoLibrary />;
}
