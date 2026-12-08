import { useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useAlbums, useArtists, useMusicSearch } from '../../api/media';
import type { Library } from '../../api/types';
import { Menu } from '../../components/Menu';
import { IconChevronDown, IconPlay } from '../../components/Icons';
import { useMusicPlayer } from '../../lib/musicPlayer';
import { usePageTitle } from '../../lib/usePageTitle';
import { AlbumTile, ArtistTile, SquareSkeleton } from './MediaCards';
import { useInfiniteSentinel } from './useInfiniteSentinel';
import { fmtClock } from '../../lib/format';

const SORTS = [
  { value: 'title', label: 'Title' },
  { value: 'artist', label: 'Artist' },
  { value: 'year', label: 'Year' },
  { value: 'added', label: 'Recently added' },
];

export default function MusicLibrary({ lib }: { lib: Library }) {
  usePageTitle(lib.name);
  const [params, setParams] = useSearchParams();
  const tab = params.get('tab') === 'artists' ? 'artists' : 'albums';
  const sort = SORTS.find((s) => s.value === params.get('sort'))?.value ?? 'title';
  const [q, setQ] = useState('');
  const searching = q.trim().length > 1;
  const albums = useAlbums(lib.id, sort, '');
  const artists = useArtists(lib.id, '');
  const results = useMusicSearch(q.trim());
  const player = useMusicPlayer();
  const active = tab === 'albums' ? albums : artists;
  const sentinel = useInfiniteSentinel(!!active.hasNextPage && !searching, active.isFetchingNextPage, () => void active.fetchNextPage(), active.data);

  const setParam = (k: string, v: string, def: string) => {
    const next = new URLSearchParams(params);
    if (v === def) next.delete(k);
    else next.set(k, v);
    setParams(next, { replace: true });
  };
  const albumItems = albums.data?.pages.flatMap((p) => p.items) ?? [];
  const artistItems = artists.data?.pages.flatMap((p) => p.items) ?? [];
  const current = SORTS.find((s) => s.value === sort) ?? SORTS[0];

  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title">
          <h1>{lib.name}</h1>
          <span>{lib.countLabel} albums</span>
        </div>
        <div className="chips" role="group" aria-label="Browse by">
          <button type="button" className={`chip focusable ${tab === 'albums' ? 'is-on' : ''}`} aria-pressed={tab === 'albums'} onClick={() => setParam('tab', 'albums', 'albums')}>Albums</button>
          <button type="button" className={`chip focusable ${tab === 'artists' ? 'is-on' : ''}`} aria-pressed={tab === 'artists'} onClick={() => setParam('tab', 'artists', 'albums')}>Artists</button>
          <button type="button" className="chip focusable" onClick={() => void player.play({ libraryId: lib.id, shuffle: true })}><IconPlay size={12} /> Shuffle all</button>
          {tab === 'albums' && (
            <Menu
              radio heading="Sort by"
              items={SORTS.map((s) => ({ key: s.value, label: s.label, selected: s.value === sort, onSelect: () => setParam('sort', s.value, 'title') }))}
              button={({ props }) => <button type="button" className="sort-btn focusable" {...props}><span>Sort: {current.label}</span><IconChevronDown size={16} /></button>}
            />
          )}
          <div className="searchbox media-search">
            <label className="sr-only" htmlFor="music-search">Search music</label>
            <input id="music-search" type="search" placeholder="Search music" value={q} onChange={(e) => setQ(e.target.value)} autoComplete="off" />
          </div>
        </div>
      </header>

      {searching ? (
        <div aria-busy={results.isFetching}>
          {results.data && results.data.tracks.length + results.data.albums.length + results.data.artists.length === 0 && <p className="empty">Nothing matches “{q.trim()}”.</p>}
          {!!results.data?.artists.length && (<><h2 className="section-title">Artists</h2><div className="grid grid-square">{results.data.artists.map((a) => <ArtistTile key={a.id} artist={a} />)}</div></>)}
          {!!results.data?.albums.length && (<><h2 className="section-title">Albums</h2><div className="grid grid-square">{results.data.albums.map((a) => <AlbumTile key={a.id} album={a} />)}</div></>)}
          {!!results.data?.tracks.length && (
            <>
              <h2 className="section-title">Tracks</h2>
              <ul className="tracklist">
                {results.data.tracks.map((t) => (
                  <li key={t.id} className="track">
                    <button type="button" className="track-num focusable" aria-label={`Play ${t.title}`} onClick={() => void player.play({ trackIds: [t.id] })}><IconPlay size={14} /></button>
                    <span className="track-text"><span className="track-title">{t.title}</span><span className="track-artist">{t.artist} · {t.album}</span></span>
                    <span className="track-codec">{t.codec}</span>
                    <span className="track-time">{t.durationMs ? fmtClock(t.durationMs) : ''}</span>
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
      ) : active.isError ? (
        <div className="page-error" role="alert">
          <p>Couldn't load this library.</p>
          <button type="button" className="btn focusable" onClick={() => void active.refetch()}>Try again</button>
        </div>
      ) : (
        <div className="grid grid-square" aria-busy={active.isLoading}>
          {active.isLoading && Array.from({ length: 18 }, (_, i) => <SquareSkeleton key={i} />)}
          {tab === 'albums' ? albumItems.map((a) => <AlbumTile key={a.id} album={a} />) : artistItems.map((a) => <ArtistTile key={a.id} artist={a} />)}
          {active.isFetchingNextPage && Array.from({ length: 6 }, (_, i) => <SquareSkeleton key={`n${i}`} />)}
        </div>
      )}
      {!searching && active.isSuccess && (tab === 'albums' ? albumItems : artistItems).length === 0 && <p className="empty">No music here yet. Tags are read in the background, so new folders can take a moment to appear.</p>}
      <div ref={sentinel} className="sentinel" aria-hidden="true" />
    </div>
  );
}
