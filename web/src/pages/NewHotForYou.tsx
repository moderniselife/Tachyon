import { useState } from 'react';
import { Link } from 'react-router-dom';
import { dayParts, useNewHot, type Coming, type NewHotForYou, type TopEntry } from '../api/categories';
import { useToggleWatchlist } from '../api/hooks';
import { useCreateRequest } from '../api/requests';
import { tmdbHref } from '../api/tmdb';
import { Art } from '../components/Art';
import { PosterCard } from '../components/Cards';
import { IconBell, IconCheck, IconPlus } from '../components/Icons';
import { usePageState } from '../lib/pageState';

/** The category chips under the tabs; they filter everything below. */
export function ChipBar({ data, chip, onChip }: { data?: NewHotForYou; chip: string; onChip: (c: string) => void }) {
  if (!data) return null;
  return (
    <div className="nhf-chips" role="group" aria-label="Category">
      {data.chips.map((c) => (
        <button key={c.id} type="button" className="nhf-chip focusable" aria-pressed={chip === c.id} onClick={() => onChip(c.id)}>{c.name}</button>
      ))}
    </div>
  );
}

function ComingAction({ c }: { c: Coming }) {
  const list = useToggleWatchlist();
  const ask = useCreateRequest();
  const [done, setDone] = useState(false);
  if (c.action === 'none') return null;
  if (c.action === 'listed' || (c.action === 'remind' && done)) {
    return <span className="nhf-act is-done"><IconCheck size={14} />On My List</span>;
  }
  if (c.action === 'requested' || (c.action === 'request' && done)) {
    return <span className="nhf-act is-done"><IconCheck size={14} />Requested</span>;
  }
  if (c.action === 'remind' && c.titleId) {
    return (
      <button type="button" className="nhf-act focusable" disabled={list.isPending} onClick={() => list.mutate({ id: c.titleId!, on: true }, { onSuccess: () => setDone(true) })} aria-label={`Remind me about ${c.title}: put it on My List`}>
        <IconBell size={14} />Remind me
      </button>
    );
  }
  if (c.action === 'request' && c.tmdbId != null) {
    return (
      <button type="button" className="nhf-act focusable" disabled={ask.isPending} onClick={() => ask.mutate({ mediaType: c.mediaType, tmdbId: c.tmdbId! }, { onSuccess: () => setDone(true) })} aria-label={`Request ${c.title}`}>
        <IconPlus size={14} />Request
      </button>
    );
  }
  return null;
}

/** Coming this week (or soon): the date, a still, why it's here and what to do about it. */
export function ComingList({ items, title, subtitle, empty }: { items: Coming[]; title: string; subtitle: string; empty: string }) {
  return (
    <section className="nhf-sec" aria-labelledby="nhf-coming">
      <div className="nhf-head">
        <h2 id="nhf-coming">{title}</h2>
        <span>{subtitle}</span>
      </div>
      {items.length === 0 ? (
        <p className="nhf-empty">{empty}</p>
      ) : (
        <ol className="nhf-coming">
          {items.map((c) => {
            const { dow, day } = dayParts(c.date);
            const href = c.titleId ? `/title/${c.titleId}` : c.tmdbId != null ? tmdbHref(c.mediaType, c.tmdbId) : null;
            const still = (
              <span className="nhf-still">
                {c.backdrop ? <img src={c.backdrop} alt="" loading="lazy" /> : <span className="nhf-still-blank" />}
              </span>
            );
            return (
              <li key={`${c.date}-${c.title}`} className="nhf-day">
                <span className="nhf-date" aria-label={new Date(c.date).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long' })}>
                  <span aria-hidden="true">{dow}</span>
                  <strong aria-hidden="true">{day}</strong>
                </span>
                <div className="nhf-entry">
                  {href ? <Link to={href} className="nhf-still-link focusable" aria-label={c.title}>{still}</Link> : still}
                  <div className="nhf-line">
                    <div className="nhf-words">
                      <strong>{c.title}</strong>
                      <span>{c.reason}</span>
                    </div>
                    <ComingAction c={c} />
                  </div>
                  {c.tags && <span className="nhf-tags">{c.tags}</span>}
                </div>
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

const STATUS: Record<TopEntry['status'], { label: string; cls: string }> = {
  library: { label: 'In your library', cls: 'is-here' },
  requested: { label: 'Requested', cls: 'is-asked' },
  none: { label: 'Not here', cls: 'is-none' },
};

function TopList({ top }: { top: NonNullable<NewHotForYou['top']> }) {
  const [all, setAll] = usePageState('all', false);
  const shown = all ? top.items : top.items.slice(0, 4);
  return (
    <section className="nhf-sec" aria-labelledby="nhf-top">
      <div className="nhf-head">
        <h2 id="nhf-top">{top.title}</h2>
        <span>{top.subtitle}</span>
      </div>
      <ol className="nhf-top">
        {shown.map((e) => {
          const it = e.item;
          const s = STATUS[e.status];
          const href = it.titleId ? `/title/${it.titleId}` : tmdbHref(it.mediaType, it.tmdbId);
          return (
            <li key={`${it.mediaType}-${it.tmdbId}`}>
              <Link to={href} className="nhf-top-row focusable" aria-label={`Number ${e.rank}: ${it.title}, ${s.label}`}>
                <span className="nhf-top-rank" aria-hidden="true">
                  <span className="nhf-num">{e.rank}</span>
                  <span className="nhf-top-poster">{it.poster && <img src={it.poster} alt="" loading="lazy" />}</span>
                </span>
                <span className="nhf-top-words">
                  <strong>{it.title}</strong>
                  <span>{e.detail}</span>
                </span>
                <span className={`nhf-status ${s.cls}`}><i aria-hidden="true" />{s.label}</span>
              </Link>
            </li>
          );
        })}
      </ol>
      {top.items.length > 4 && (
        <button type="button" className="nhf-all focusable" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? 'Show fewer' : `See all ${top.items.length}`}
        </button>
      )}
    </section>
  );
}

/** For you: coming this week, the Top 10 for the chip, what everyone here watches, what just arrived. */
export function ForYou({ chip, region }: { chip: string; region?: string }) {
  const { data, isLoading, isError, refetch } = useNewHot(chip, region, 7);
  if (isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn’t load New &amp; Hot.</p>
        <button type="button" className="btn focusable" onClick={() => void refetch()}>Try again</button>
      </div>
    );
  }
  if (isLoading || !data) return <p className="empty">Loading…</p>;
  return (
    <div className="nhf">
      <ComingList
        items={data.coming}
        title={data.comingTitle ?? 'Coming this week'}
        subtitle={data.comingSubtitle ?? 'New seasons of shows you watch, and films like the ones you finish'}
        empty="Nothing dated yet for what you watch. Coming soon looks further ahead."
      />
      {data.top && <TopList top={data.top} />}
      {data.watching.length > 0 && (
        <section className="nhf-sec nhf-rowsec" aria-labelledby="nhf-here">
          <div className="nhf-head">
            <h2 id="nhf-here">Everyone here is watching</h2>
            <span>Most played on this server this week</span>
          </div>
          <div className="nhf-row">
            {data.watching.map((w) => (
              <div key={w.card.id} className="nhf-here">
                <PosterCard item={w.card} badge={false} />
                <span className="nhf-here-sub">{w.people} people · {w.card.title}</span>
              </div>
            ))}
          </div>
        </section>
      )}
      {data.arrived.length > 0 && (
        <section className="nhf-sec nhf-rowsec" aria-labelledby="nhf-new">
          <div className="nhf-head">
            <h2 id="nhf-new">Just arrived</h2>
            <span>New in your library this week</span>
          </div>
          <div className="nhf-row">
            {data.arrived.map((a) => (
              <Link key={a.card.id} to={`/title/${a.card.id}`} className="nhf-new focusable" aria-label={`${a.card.title}, ${a.tag}`}>
                <Art art={a.card.art} variant="thumb" title={a.card.title} className="card-art nhf-new-art" titleClassName="card-art-title" width={480}>
                  <span className="nhf-new-tag" aria-hidden="true">{a.tag}</span>
                </Art>
                <span className="nhf-new-name">{a.card.title}</span>
              </Link>
            ))}
          </div>
        </section>
      )}
    </div>
  );
}

/** Coming soon: the next two months for this profile. */
export function ComingSoon({ chip, region }: { chip: string; region?: string }) {
  const { data, isLoading } = useNewHot(chip, region, 60);
  if (isLoading || !data) return <p className="empty">Loading…</p>;
  return (
    <ComingList
      items={data.coming}
      title="Coming soon"
      subtitle="The next two months: new episodes of what you watch, what you asked for, and films like ones you finish"
      empty="Nothing coming up yet for what you watch."
    />
  );
}

export function useForYouChips(chip: string, region?: string) {
  return useNewHot(chip, region, 7);
}
