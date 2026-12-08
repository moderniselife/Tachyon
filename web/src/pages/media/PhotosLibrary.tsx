import { useCallback, useMemo, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { mediaUrl } from '../../api/client';
import { usePhotoFolders, usePhotoMonths, usePhotos } from '../../api/media';
import type { Library, PhotoCard } from '../../api/types';
import { IconBack, IconChevronDown } from '../../components/Icons';
import { Menu } from '../../components/Menu';
import { Skel } from '../../components/Skeleton';
import { groupByMonth, monthLabel } from '../../lib/justified';
import { usePageTitle } from '../../lib/usePageTitle';
import { JustifiedGrid } from './JustifiedGrid';
import { Lightbox } from './Lightbox';
import { useInfiniteSentinel } from './useInfiniteSentinel';

function Timeline({ lib, month, folder, sort }: { lib: Library; month: string; folder: string; sort: string }) {
  const q = usePhotos(lib.id, month, folder, sort);
  const [open, setOpen] = useState<number | null>(null);
  const items: PhotoCard[] = useMemo(() => q.data?.pages.flatMap((p) => p.items) ?? [], [q.data]);
  const groups = useMemo(() => groupByMonth(items), [items]);
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = q;
  const more = useCallback(() => void fetchNextPage(), [fetchNextPage]);
  const sentinel = useInfiniteSentinel(!!hasNextPage, isFetchingNextPage, more, q.data);
  const onNearEnd = useCallback(() => { if (hasNextPage && !isFetchingNextPage) void fetchNextPage(); }, [hasNextPage, isFetchingNextPage, fetchNextPage]);

  if (q.isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn't load photos.</p>
        <button type="button" className="btn focusable" onClick={() => void q.refetch()}>Try again</button>
      </div>
    );
  }
  let offset = 0;
  return (
    <>
      <div className="timeline" aria-busy={q.isLoading}>
        {q.isLoading && <Skel style={{ height: 420, borderRadius: 8 }} />}
        {groups.map((g) => {
          const start = offset;
          offset += g.items.length;
          return (
            <section key={g.key} aria-label={monthLabel(g.key)}>
              <h2 className="month-head">{monthLabel(g.key)}<span>{g.items.length}{hasNextPage ? '+' : ''}</span></h2>
              <JustifiedGrid items={g.items} offset={start} onOpen={setOpen} />
            </section>
          );
        })}
      </div>
      {q.isSuccess && items.length === 0 && <p className="empty">No photos here yet.</p>}
      <div ref={sentinel} className="sentinel" aria-hidden="true" />
      {open !== null && <Lightbox photos={items} index={Math.min(open, items.length - 1)} onIndex={setOpen} onClose={() => setOpen(null)} onNearEnd={onNearEnd} />}
    </>
  );
}

function Albums({ lib }: { lib: Library }) {
  const { data, isLoading } = usePhotoFolders(lib.id);
  return (
    <div className="grid grid-square" aria-busy={isLoading}>
      {isLoading && Array.from({ length: 8 }, (_, i) => <Skel key={i} style={{ aspectRatio: '4 / 3' }} />)}
      {data?.map((f) => {
        const cover = mediaUrl(f.cover, 480);
        return (
          <Link key={f.path} to={`?folder=${encodeURIComponent(f.path)}`} className="card card-poster card-square photo-folder has-caption" aria-label={`${f.name}, ${f.count} photos`}>
            <div className="art card-art" style={{ '--art-bg': '#1a1e2a', '--art-ink': '#f2f4f8' } as React.CSSProperties}>
              {cover && <img src={cover} alt="" loading="lazy" decoding="async" className="is-loaded" />}
            </div>
            <span className="card-name">{f.name}</span>
            <span className="card-sub">{f.count.toLocaleString('en-US')} photos</span>
          </Link>
        );
      })}
      {data && data.length === 0 && <p className="empty">No folders with photos.</p>}
    </div>
  );
}

export default function PhotosLibrary({ lib }: { lib: Library }) {
  usePageTitle(lib.name);
  const [params, setParams] = useSearchParams();
  const tab = params.get('tab') === 'albums' ? 'albums' : 'timeline';
  const folder = params.get('folder') ?? '';
  const month = params.get('month') ?? '';
  const sort = params.get('sort') === 'oldest' ? 'oldest' : 'newest';
  const months = usePhotoMonths(lib.id);
  const setParam = (k: string, v: string, def = '') => {
    const next = new URLSearchParams(params);
    if (v === def) next.delete(k);
    else next.set(k, v);
    setParams(next, { replace: true });
  };

  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title">
          <h1>{folder ? folder.split('/').pop() : lib.name}</h1>
          <span>{folder ? folder : `${lib.countLabel} photos`}</span>
        </div>
        <div className="chips" role="group" aria-label="View">
          {folder ? (
            <button type="button" className="chip focusable" onClick={() => setParam('folder', '')}><IconBack size={14} /> All albums</button>
          ) : (
            <>
              <button type="button" className={`chip focusable ${tab === 'timeline' ? 'is-on' : ''}`} aria-pressed={tab === 'timeline'} onClick={() => setParam('tab', 'timeline', 'timeline')}>Timeline</button>
              <button type="button" className={`chip focusable ${tab === 'albums' ? 'is-on' : ''}`} aria-pressed={tab === 'albums'} onClick={() => setParam('tab', 'albums', 'timeline')}>Albums</button>
            </>
          )}
          {(tab === 'timeline' || folder) && (
            <>
              <Menu
                radio heading="Jump to month" className="menu-scroll"
                items={[{ key: '', label: 'All time', selected: month === '', onSelect: () => setParam('month', '') }, ...(months.data ?? []).map((m) => ({ key: m.key, label: `${monthLabel(m.key)} (${m.count})`, selected: month === m.key, onSelect: () => setParam('month', m.key) }))]}
                button={({ props }) => <button type="button" className="sort-btn focusable" {...props}><span>{month ? monthLabel(month) : 'All time'}</span><IconChevronDown size={16} /></button>}
              />
              <button type="button" className="chip focusable" aria-pressed={sort === 'oldest'} onClick={() => setParam('sort', sort === 'oldest' ? 'newest' : 'oldest', 'newest')}>{sort === 'oldest' ? 'Oldest first' : 'Newest first'}</button>
            </>
          )}
        </div>
      </header>
      {tab === 'albums' && !folder ? <Albums lib={lib} /> : <Timeline key={`${month}|${folder}|${sort}`} lib={lib} month={month} folder={folder} sort={sort} />}
    </div>
  );
}
