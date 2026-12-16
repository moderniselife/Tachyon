import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { mediaUrl } from '../api/client';
import { useCategoryPage, type CategoryKind, type CategorySort } from '../api/categories';
import { useCreateRequest } from '../api/requests';
import { tmdbHref } from '../api/tmdb';
import type { RequestSuggestion } from '../api/taste';
import { Art } from '../components/Art';
import { kindYear, PosterCard, PosterSkeleton } from '../components/Cards';
import { IconBack, IconChevronDown } from '../components/Icons';
import { Menu } from '../components/Menu';
import { usePageTitle } from '../lib/usePageTitle';

const SORTS: { id: CategorySort; label: string }[] = [
  { id: 'best', label: 'Best rated' },
  { id: 'newest', label: 'Newest' },
  { id: 'added', label: 'Recently added' },
  { id: 'name', label: 'A to Z' },
];

function plural(n: number, one: string, many: string) {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

/** A title the server doesn't have, with Request under it. */
function ToRequest({ item }: { item: RequestSuggestion }) {
  const create = useCreateRequest();
  const asked = item.requested || create.isSuccess;
  return (
    <div className="catp-ask">
      <Link to={tmdbHref(item.mediaType, item.tmdbId)} className="catp-ask-art focusable" aria-label={`${item.title}, not on the server`}>
        <Art art={{ poster: item.poster, backdrop: null, thumb: null, bg: '#1c1f27', ink: '#f2f3f5' }} variant="poster" title={item.title} className="card-art" titleClassName="card-art-title" width={360} />
      </Link>
      <span className="catp-ask-name">{item.title}</span>
      <button
        type="button"
        className="catp-ask-btn focusable"
        disabled={asked || create.isPending}
        onClick={() => create.mutate({ mediaType: item.mediaType, tmdbId: item.tmdbId })}
      >
        {asked ? 'Requested' : create.isPending ? 'Asking…' : 'Request'}
      </button>
      {create.isError && <span className="catp-ask-err" role="alert">Couldn’t request it. Open it to try again.</span>}
    </div>
  );
}

/** One category: what the library has, narrowed and sorted, and what it could ask for. */
export default function Category() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const kind = (['shows', 'movies'].includes(params.get('kind') ?? '') ? params.get('kind') : 'all') as CategoryKind;
  const sort = (SORTS.find((s) => s.id === params.get('sort'))?.id ?? 'best') as CategorySort;
  const withChip = params.get('with');
  const q = useCategoryPage(id, kind, withChip, sort);
  const first = q.data?.pages[0];
  usePageTitle(first?.name ?? 'Category');
  const set = (k: string, v: string | null) => {
    const next = new URLSearchParams(params);
    if (v == null) next.delete(k);
    else next.set(k, v);
    setParams(next, { replace: true });
  };
  if (q.isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn’t load this category.</p>
        <button type="button" className="btn focusable" onClick={() => void q.refetch()}>Try again</button>
      </div>
    );
  }
  const items = q.data?.pages.flatMap((p) => p.items) ?? [];
  const backdrop = items.find((t) => t.art.backdrop)?.art.backdrop;
  const wide = backdrop ? mediaUrl(backdrop, 1600) : null;
  const total = first?.libraryCount ?? 0;
  const more = first?.requestCount ?? 0;
  const counts = first
    ? `${plural(total, 'title', 'titles')} in your library${more > 0 && (first.toRequest?.length ?? 0) > 0 ? `, ${more.toLocaleString()} more you can ask for` : ''}.`
    : '';
  return (
    <div className="catp">
      {wide && <img className="catp-art" src={wide} alt="" />}
      <div className="catp-shade" aria-hidden="true" />
      <div className="catp-body">
        <button type="button" className="catp-back focusable" aria-label="Back" onClick={() => navigate(-1)}><IconBack size={22} /></button>
        <header className="catp-head">
          <h1>{first?.name ?? ' '}</h1>
          {first && <p>{first.description} {counts}</p>}
        </header>
        <div className="catp-filters">
          {!first?.only && (
            <div className="catp-kinds" role="group" aria-label="Show">
              {(['all', 'shows', 'movies'] as const).map((k) => (
                <button key={k} type="button" className="catp-pill focusable" aria-pressed={kind === k} onClick={() => set('kind', k === 'all' ? null : k)}>
                  {k === 'all' ? 'All' : k === 'shows' ? 'Shows' : 'Movies'}
                </button>
              ))}
            </div>
          )}
          <Menu
            heading="Sort"
            showHeading={false}
            align="end"
            items={SORTS.map((s) => ({ key: s.id, label: s.label, selected: s.id === sort, onSelect: () => set('sort', s.id === 'best' ? null : s.id) }))}
            button={({ props }) => <button type="button" className="catp-sort focusable" {...props}>{SORTS.find((s) => s.id === sort)?.label}<IconChevronDown size={14} /></button>}
          />
        </div>
        {(first?.narrow.length ?? 0) > 0 && (
          <section className="catp-narrow" aria-labelledby="catp-narrow">
            <h2 id="catp-narrow">Narrow it down</h2>
            <div className="catp-chips">
              {withChip && !first?.narrow.some((n) => n.id === withChip) && (
                <button type="button" className="catp-chip focusable" aria-pressed onClick={() => set('with', null)}>{withChip}</button>
              )}
              {first?.narrow.map((n) => (
                <button key={n.id} type="button" className="catp-chip focusable" aria-pressed={withChip === n.id} onClick={() => set('with', withChip === n.id ? null : n.id)}>{n.name}</button>
              ))}
            </div>
          </section>
        )}
        <section className="catp-have" aria-labelledby="catp-have">
          <h2 id="catp-have">In your library</h2>
          {q.isLoading ? (
            <div className="catp-grid" aria-busy="true">{Array.from({ length: 12 }, (_, i) => <PosterSkeleton key={i} caption />)}</div>
          ) : items.length === 0 ? (
            <p className="empty">Nothing in your library fits{withChip ? ' with that filter' : ''} yet.</p>
          ) : (
            <div className="catp-grid">{items.map((t) => <PosterCard key={t.id} item={t} badge={false} line={kindYear(t)} />)}</div>
          )}
          {q.hasNextPage && (
            <button type="button" className="catp-more focusable" disabled={q.isFetchingNextPage} onClick={() => void q.fetchNextPage()}>
              {q.isFetchingNextPage ? 'Loading…' : total - items.length <= 200 ? `Show all ${total.toLocaleString()}` : 'Show more'}
            </button>
          )}
        </section>
        {(first?.toRequest?.length ?? 0) > 0 && (
          <section className="catp-asks" aria-labelledby="catp-asks">
            <div className="catp-asks-head">
              <h2 id="catp-asks">Not on the server yet</h2>
              <span>Popular in this category: ask and it arrives on its own</span>
            </div>
            <div className="catp-asks-row">{first!.toRequest!.map((r) => <ToRequest key={`${r.mediaType}-${r.tmdbId}`} item={r} />)}</div>
          </section>
        )}
      </div>
    </div>
  );
}
