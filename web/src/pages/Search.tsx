import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useAiSearch, useAiStatus } from '../api/ai';
import { useLibraries, useSearch } from '../api/hooks';
import { useMusicSearch } from '../api/media';
import { useBookSearch, useMusicSearch as useMusicCatalog } from '../api/requests';
import { useRequestsStatus, useTmdbSearch } from '../api/requests';
import { RequestBookTile, RequestPosterCard } from '../components/SearchTiles';
import { fold, mixTitles, rankByMatch } from '../lib/searchMix';
import { useYouTubeStatus } from '../api/youtube';
import { notInLibrary } from '../lib/notInLibrary';
import { Link } from 'react-router-dom';
import { MusicResults, musicHits } from './media/MusicResults';
import { LiveSearchResults } from '../livetv/LiveSearchResults';
import { PosterCard, PosterSkeleton } from '../components/Cards';
import { HiddenResults } from '../components/HiddenResults';
import { Discover, SearchKinds, useSearchKinds, type DiscoverKind } from '../components/Discover';
import { BookTile } from './media/MediaCards';
import { useBooks } from '../api/media';
import { IconSearch } from '../components/Icons';
import { describeRules } from '../lib/ai';
import { usePageTitle } from '../lib/usePageTitle';
import { CategoryPicker, parseCats, parseMatch } from '../components/CategoryPills';

export default function Search() {
  const [params, setParams] = useSearchParams();
  const urlQ = params.get('q') ?? '';
  const ai = useAiStatus();
  const canAsk = !!ai.data?.features.search;
  const ask = canAsk && params.get('mode') === 'ask';
  const [value, setValue] = useState(urlQ);
  const [debounced, setDebounced] = useState(urlQ);
  // Natural-language questions cost a model call, so they run on Enter, not on every keystroke.
  const [asked, setAsked] = useState(ask ? urlQ : '');
  usePageTitle(urlQ ? `Search: ${urlQ}` : 'Search');

  useEffect(() => setValue(urlQ), [urlQ]);
  useEffect(() => {
    if (ask) return;
    const t = setTimeout(() => {
      setDebounced(value);
      if (value !== urlQ) {
        // keep the pills and the kind in the address while typing
        const next = new URLSearchParams(params);
        if (value) next.set('q', value);
        else next.delete('q');
        setParams(next, { replace: true });
      }
    }, 300);
    return () => clearTimeout(t);
  }, [value, ask]); // eslint-disable-line react-hooks/exhaustive-deps

  const setMode = (m: 'text' | 'ask') => {
    const next: Record<string, string> = {};
    if (value) next.q = value;
    if (m === 'ask') next.mode = 'ask';
    setParams(next, { replace: true });
    if (m === 'ask') setAsked(value.trim());
    else setDebounced(value);
  };
  const submit = () => {
    const q = value.trim();
    if (!ask) return;
    setAsked(q);
    setParams(q ? { q, mode: 'ask' } : { mode: 'ask' }, { replace: true });
  };

  // What Search looks through (the chips), kept in the address so it survives typing and Back.
  const kinds = useSearchKinds();
  const wanted = params.get('kind') as DiscoverKind | null;
  const kind: DiscoverKind = kinds.some((k) => k[0] === wanted) ? wanted! : 'video';
  const setKind = (k: DiscoverKind) => {
    const next = new URLSearchParams(params);
    if (k === 'video') next.delete('kind');
    else next.set('kind', k);
    setParams(next, { replace: true });
  };
  const video = kind === 'video';
  const bookKind = kind === 'audiobook' || kind === 'ebook' ? kind : null;

  const cats = parseCats(params.get('cat'));
  const setCats = (ids: string[]) => {
    const next = new URLSearchParams(params);
    if (ids.length) next.set('cat', ids.join(','));
    else next.delete('cat');
    setParams(next, { replace: true });
  };
  const match = parseMatch(params.get('match'));
  const setMatch = (m: 'all' | 'any') => {
    const next = new URLSearchParams(params);
    if (m === 'any') next.set('match', m);
    else next.delete('match');
    setParams(next, { replace: true });
  };
  const text = useSearch(ask || !video ? '' : debounced, cats, match);
  const { data: libraries } = useLibraries();
  const { data: reqs } = useRequestsStatus();
  const { data: yt } = useYouTubeStatus();
  const hasMusic = !!libraries?.some((l) => l.kind === 'music');
  const music = useMusicSearch(!ask && hasMusic && kind === 'music' ? debounced.trim() : '');
  const musicCount = !ask && kind === 'music' ? musicHits(music.data) : 0;
  const books = useBooks('', bookKind ?? '', '', 'title', !ask && bookKind ? debounced.trim() : '');
  const bookItems = bookKind && debounced.trim() ? (books.data?.pages.flatMap((p) => p.items) ?? []) : [];
  // TMDB runs beside the library search, never in front of it.
  const tmdb = useTmdbSearch(!ask && video && reqs?.enabled && cats.length === 0 ? debounced.trim() : '', !!reqs?.enabled && video && cats.length === 0);
  const smart = useAiSearch(asked, ask);
  const q = ask ? smart : text;
  const items = (ask ? smart.data?.items : text.data?.items) ?? [];
  const active = (ask ? asked : debounced).trim();
  const has = active.length > 0;
  // Matches in a category this profile hid: kept out of the results, listed collapsed at the very bottom.
  const hiddenItems = (ask ? [] : text.data?.hidden) ?? [];
  const more = notInLibrary(tmdb.data?.items ?? [], [...items, ...hiddenItems].map((t) => t.id));
  // Library and not-in-library titles share one grid, best match first (the pill says which is which).
  const mixed = ask ? [] : mixTitles(items, more, active);
  const shown = ask ? items.length : mixed.length;
  // Music and books the server can't play but can fetch, mixed in the same way.
  const askMusic = useMusicCatalog(!ask && kind === 'music' && reqs?.music ? debounced.trim() : '', !!reqs?.music);
  const askBooks = useBookSearch(!ask && bookKind && reqs?.books ? debounced.trim() : '', bookKind ?? 'audiobook');
  const askBookItems = bookKind && reqs?.books && debounced.trim().length > 1 ? (askBooks.data?.books ?? []) : [];
  const haveBook = new Set(bookItems.map((b) => fold(`${b.title} ${b.author ?? ''}`)));
  const mixedBooks = rankByMatch<{ name: string; node: JSX.Element }>(
    [
      ...bookItems.map((b) => ({ name: b.title, node: <BookTile key={b.id} book={b} pill /> })),
      ...askBookItems.filter((b) => !b.inLibrary && !haveBook.has(fold(`${b.title} ${b.author ?? ''}`))).map((b) => ({ name: b.title, node: <RequestBookTile key={b.work} b={b} kind={bookKind!} /> })),
    ],
    active,
    (x) => x.name,
  ).map((x) => x.node);
  const chips = ask && smart.data?.mode === 'ai' ? describeRules(smart.data.rules) : [];

  return (
    <div className="search-page">
      <form className={`searchbox searchbox-page ${ask ? 'searchbox-own' : ''}`} role="search" onSubmit={(e) => { e.preventDefault(); submit(); }}>
        <IconSearch size={20} />
        <label className="sr-only" htmlFor="page-search">{ask ? 'Describe what you want to watch' : 'Search titles'}</label>
        <input
          id="page-search"
          type="search"
          placeholder={ask ? 'Describe it: 90s heist films we haven’t seen' : kind === 'music' ? 'Search artists, albums and songs' : kind === 'audiobook' ? 'Search audiobooks, authors and series' : kind === 'ebook' ? 'Search e-books, authors and series' : 'Search shows, movies and anime'}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          autoComplete="off"
          
        />
      </form>
      <div className="search-filters">
        {!ask && <SearchKinds kinds={kinds} kind={kind} onKind={setKind} />}
        {!ask && video && <CategoryPicker kind="all" selected={cats} onChange={setCats} match={match} onMatch={setMatch} />}
        {canAsk && video && (
          <div className="search-modes" role="group" aria-label="Search mode">
            <button type="button" className={`chip focusable ${!ask ? 'is-on' : ''}`} aria-pressed={!ask} onClick={() => setMode('text')}>Titles</button>
            <button type="button" className={`chip focusable ${ask ? 'is-on' : ''}`} aria-pressed={ask} onClick={() => setMode('ask')}>Ask</button>
            {ask && <span className="search-hint">Press Enter to ask</span>}
          </div>
        )}
      </div>
      <div aria-live="polite" className="search-status">
        {has && video && q.data && `${shown} result${shown === 1 ? '' : 's'} for “${active}”`}
        {has && kind === 'music' && music.data && `${musicCount} result${musicCount === 1 ? '' : 's'} for “${active}”`}
        {has && bookKind && books.data && `${mixedBooks.length} result${mixedBooks.length === 1 ? '' : 's'} for “${active}”`}
        {ask && has && !q.data && !q.isError && 'Thinking…'}
      </div>
      {chips.length > 0 && (
        <div className="search-understood" aria-label="How the search was understood">
          <span>Looking for</span>
          {chips.map((c) => <span key={c} className="chip is-static">{c}</span>)}
        </div>
      )}
      {ask && smart.data?.mode === 'ai' && smart.data.explanation && <p className="search-note">{smart.data.explanation}</p>}
      {ask && smart.data?.fallback && <p className="search-note" role="status">Could not interpret that, so this is a plain title search instead.</p>}
      {!has && ask && <p className="empty">Describe what you are in the mood for and press Enter.</p>}
      {!has && !ask && <Discover kind={kind} />}
      {video && <>
      {has && q.isError && <p className="empty" role="alert">Search failed. Check the connection and try again.</p>}
      {(shown > 0 || (has && !q.data && !q.isError)) && <div className="grid" aria-busy={q.isFetching}>
        {has && !q.data && !q.isError && Array.from({ length: 12 }, (_, i) => <PosterSkeleton key={i} caption />)}
        {ask
          ? items.map((t) => <PosterCard key={t.id} item={t} caption />)
          : mixed.map((m) => (m.type === 'library' ? <PosterCard key={m.item.id} item={m.item} caption pill="play" /> : <RequestPosterCard key={`${m.hit.mediaType}-${m.hit.tmdbId}`} h={m.hit} />))}
      </div>}
      {has && !ask && reqs?.enabled && tmdb.isFetching && !tmdb.data && <p className="search-note" role="status">Looking for more…</p>}
      {has && !ask && reqs?.enabled && tmdb.isError && <p className="search-note" role="status">Couldn’t reach TMDB.</p>}
      {has && !ask && <LiveSearchResults q={active} />}
      {has && q.data && shown === 0 && !tmdb.isFetching && <p className="empty">No matches.</p>}
      {has && !ask && yt?.available && <p className="search-note"><Link className="focusable" to={`/youtube?q=${encodeURIComponent(active)}`}>Search YouTube for “{active}”</Link></p>}
      {has && !ask && q.data && reqs?.canRequest && more.length === 0 && !tmdb.isFetching && <p className="search-note">Not finding it? <Link className="focusable" to={`/requests?q=${encodeURIComponent(active)}`}>Request “{active}”</Link></p>}
      {has && !ask && <HiddenResults items={hiddenItems} resetKey={active} />}
      </>}
      {kind === 'music' && has && <>
        {music.isError && <p className="empty" role="alert">Search failed. Check the connection and try again.</p>}
        {music.data && (musicCount > 0 || askMusic.data) && <div className="search-music"><MusicResults data={music.data} heading="" query={active} askArtists={reqs?.music ? (askMusic.data?.artists ?? []) : undefined} askAlbums={reqs?.music ? (askMusic.data?.albums ?? []) : undefined} /></div>}
        {reqs?.music && askMusic.isError && <p className="search-note" role="alert">Couldn’t search for music to request.</p>}
        {reqs?.music && askMusic.isFetching && !askMusic.data && <p className="search-note" role="status">Looking for music to request…</p>}
        {music.data && musicCount === 0 && !askMusic.isFetching && !(askMusic.data?.artists.length || askMusic.data?.albums.length) && <p className="empty">No music matches.</p>}
      </>}
      {bookKind && has && <>
        {books.isError && <p className="empty" role="alert">Search failed. Check the connection and try again.</p>}
        {mixedBooks.length > 0 && <div className="grid" aria-busy={books.isFetching}>{mixedBooks}</div>}
        {reqs?.books && askBooks.isError && <p className="search-note" role="alert">Couldn’t search for books to request.</p>}
        {reqs?.books && askBooks.isFetching && !askBooks.data && <p className="search-note" role="status">Looking for books to request…</p>}
        {books.data && mixedBooks.length === 0 && !askBooks.isFetching && <p className="empty">No {bookKind === 'audiobook' ? 'audiobooks' : 'e-books'} match.</p>}
      </>}
    </div>
  );
}
