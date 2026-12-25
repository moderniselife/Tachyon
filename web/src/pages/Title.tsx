import '../styles/missing.css';
import { lazy, Suspense, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { createQueue, useChildren, useMarkWatched, useMarks, usePlaylistActions, usePlaylists, useRate, useStatus, useTitle, useToggleFavorite, useToggleWatchlist } from '../api/hooks';
import { api, mediaUrl } from '../api/client';
import { useMissing, useRequestsStatus } from '../api/requests';
import type { Art as ArtT, EpisodeCard, TitleCard, Trailer, Version } from '../api/types';
import { Art } from '../components/Art';
import { useAmbient } from '../components/Ambient';
import { DownloadButton } from '../components/DownloadButton';
import { Badge } from '../components/Badge';
import { ShareButton } from '../components/ShareButton';
import { IconBack, IconCheck, IconHeart, IconList, IconPlay, IconPlus, IconShuffle, IconStar, IconThumbDown } from '../components/Icons';
import { Menu } from '../components/Menu';
import { MoreWays } from '../components/MoreWays';
import { MoreActions } from '../components/MoreActions';
import { TestConnectionButton } from '../components/ConnectionTest';
import { WrongLanguage, type WrongLanguageTarget } from '../components/WrongLanguage';
import { ReportIssue } from '../components/ReportIssue';
import { LibraryRequestStrip } from '../components/RequestStrip';
import { MissingEpisodeRow, MissingSeasonPanel, MissingSummary, UpcomingSeasonPanel } from '../components/Missing';
import { PlayLink } from '../components/PlayLink';
import { RecapCard } from '../components/Recap';
import { RichText } from '../components/RichText';
import { CastRow, CrewLine, FactsBlock, KeywordChips, MoreLikeThis, RatingsBar } from '../components/TitleExtras';
import { TrailerModal } from '../components/TrailerModal';
import { Skel } from '../components/Skeleton';
import { StopNotice } from '../components/StopNotice';
import { useAuth } from '../lib/auth';
import { fmtDuration, fmtLeft, fmtSeconds, plural, seasonNumberOf, yearRange } from '../lib/format';
import { browserRegion, pickCertification } from '../lib/titleFacts';
import { WatchedButton, useWatchedToggle } from '../components/WatchedButton';
import { usePageTitle } from '../lib/usePageTitle';
import { SCRIM_MAX, scrimForImage } from '../lib/artContrast';
import { defaultVersion, editionName, groupByEdition, versionText } from '../lib/versions';
import { usePageState } from '../lib/pageState';
import { useCropFocus } from '../lib/cropFocus';

const PAGE = 100;

// Admin-only editing: its code is only fetched for admins.
const LanguageNotice = lazy(() => import('../admin/LanguageNotice'));
const TitleTools = lazy(() => import('../admin/edit/TitleTools'));
const CopyToLocal = lazy(() => import('../admin/CopyToLocal'));
const SplitVersion = lazy(() => import('../admin/edit/TitleTools').then((m) => ({ default: m.SplitVersion })));

function BackLink() {
  const navigate = useNavigate();
  const location = useLocation();
  const canGoBack = location.key !== 'default';
  return canGoBack ? (
    <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={20} />Back</button>
  ) : (
    <Link to="/" className="back-link focusable"><IconBack size={20} />Home</Link>
  );
}

/** "Not for me": one star (2 of 10), so recommendations leave it and titles like it out. */
const DISLIKE_RATING = 2;

/** The heart and a 1-5 star rating for one episode: how Discover tells a great episode from a dud. */
export function EpisodeMarks({ ep }: { ep: EpisodeCard }) {
  const { data: marks } = useMarks();
  const fav = useToggleFavorite();
  const rate = useRate();
  const loved = marks?.favorites.includes(ep.id) ?? false;
  const mine = marks?.ratings[ep.id];
  const stars = mine ? Math.round(mine / 2) : 0;
  // Mark this one episode watched, and tap again to take it back (the same routes as the whole show's button)
  const { mutateAsync: sendWatched } = useMarkWatched(ep.id);
  const seen = useWatchedToggle(!!ep.watched, sendWatched);
  return (
    <div className="ep-marks">
      <button type="button" className={`ep-mark focusable ${seen.watched ? 'is-on' : ''}`} aria-pressed={seen.watched} aria-label={seen.watched ? `Watched ${ep.code}. Tap to mark unwatched` : `Mark ${ep.code} watched`} title={seen.watched ? 'Watched (tap to undo)' : 'Mark watched'} onClick={seen.toggle}>
        <IconCheck size={18} />
      </button>
      {seen.note && <span className="ep-note" role="status" aria-live="polite">{seen.note}</span>}
      <button type="button" className={`ep-mark focusable ${loved ? 'is-on' : ''}`} aria-pressed={loved} aria-label={loved ? `Loved ${ep.code}` : `Love ${ep.code}`} title={loved ? 'Loved' : 'Love this episode'} onClick={() => fav.mutate({ id: ep.id, on: !loved })}>
        <IconHeart size={18} />
      </button>
      <Menu
        heading={`Rate ${ep.code}`}
        radio
        items={[5, 4, 3, 2, 1].map((n) => ({ key: String(n), label: `${'★'.repeat(n)}${'☆'.repeat(5 - n)}`, selected: stars === n, onSelect: () => rate.mutate({ id: ep.id, rating: n * 2 }) })).concat(mine ? [{ key: 'clear', label: 'Clear rating', selected: false, onSelect: () => rate.mutate({ id: ep.id, rating: null }) }] : [])}
        button={({ props }) => (
          <button type="button" className={`ep-mark focusable ${stars ? 'is-on' : ''}`} aria-label={stars ? `Your rating: ${stars} of 5` : `Rate ${ep.code}`} title={stars ? `You gave it ${stars} of 5` : 'Rate this episode'} {...props}>
            <IconStar size={18} />{stars > 0 && <span>{stars}</span>}
          </button>
        )}
      />
    </div>
  );
}

function credits(ep: EpisodeCard): string {
  const c = ep.credits;
  if (!c) return '';
  const parts: string[] = [];
  if (c.directors.length) parts.push(`Directed by ${c.directors.join(', ')}`);
  if (c.writers.length) parts.push(`Written by ${c.writers.join(', ')}`);
  if (c.guestStars.length) parts.push(`Guest starring ${c.guestStars.slice(0, 4).map((g) => g.name).join(', ')}`);
  return parts.join(' · ');
}

function EpisodeRow({ ep, current, readyMs }: { ep: EpisodeCard; current: boolean; readyMs: number }) {
  const left = !ep.watched ? fmtLeft(ep.durationMs, ep.positionMs) : '';
  const state = ep.watched ? 'Watched' : left || (ep.ready && readyMs >= 1000 ? `Starts in ${fmtSeconds(readyMs, 1)}` : '');
  const pct = ep.watched ? 100 : Math.round((ep.progress ?? 0) * 100);
  const who = credits(ep);
  return (
    <li className="ep-item">
      <PlayLink id={ep.id} className={`ep focusable ${current ? 'is-current' : ''}`} aria-label={`${ep.code}, ${ep.title}${state ? `, ${state}` : ''}`}>
        <Art art={ep.art} variant="thumb" showTitle={false} className="ep-thumb" width={400}>
          {pct > 0 && <div className="pbar" aria-hidden="true"><i style={{ width: `${pct}%` }} /></div>}
        </Art>
        <div className="ep-text">
          <span className="ep-code">
            {ep.code}{ep.durationMs ? ` · ${fmtDuration(ep.durationMs)}` : ''}
            {ep.rating != null && <span className="ep-score" title="TMDB rating"> · ★ {ep.rating.toFixed(1)}</span>}
          </span>
          <span className="ep-title">{ep.title}</span>
          {ep.overview && <span className="ep-blurb">{ep.overview}</span>}
          {who && <span className="ep-credits">{who}</span>}
        </div>
        <span className={`ep-state ${state.startsWith('Ready') ? 'is-ready' : ''}`}>{state}</span>
      </PlayLink>
      <EpisodeMarks ep={ep} />
    </li>
  );
}

function EpisodeSkeletons() {
  return (
    <ul className="eps" aria-hidden="true">
      {Array.from({ length: 4 }, (_, i) => (
        <li key={i}><div className="ep">
          <Skel className="ep-thumb" />
          <div className="ep-text"><Skel className="skel-text" style={{ width: 90, height: 14 }} /><Skel className="skel-text" style={{ width: '45%', height: 20 }} /><Skel className="skel-text" style={{ width: '70%', height: 14 }} /></div>
        </div></li>
      ))}
    </ul>
  );
}

function Stars({ value, onRate }: { value: number | null | undefined; onRate: (r: number | null) => void }) {
  // Ten steps (half stars out of five): each star button sets its right or left half on shift.
  const stars = [1, 2, 3, 4, 5];
  const v = value ?? 0;
  return (
    <span className="rating" role="group" aria-label="Your rating">
      {stars.map((n) => (
        <button key={n} type="button" className={`focusable ${v >= n * 2 ? 'is-on' : ''}`} aria-label={`${n} star${n > 1 ? 's' : ''}`} aria-pressed={v === n * 2} onClick={() => onRate(v === n * 2 ? null : n * 2)}>
          <IconStar size={22} />
        </button>
      ))}
    </span>
  );
}

/** Which copy to play when a movie or episode has more than one (grouped by edition). */
function VersionPicker({ versions, value, onChange }: { versions: Version[]; value: string; onChange: (fileId: string) => void }) {
  const groups = groupByEdition(versions);
  const grouped = groups.length > 1;
  return (
    <label className="version-pick">
      <span>Version</span>
      <select className="focusable" value={value} onChange={(e) => onChange(e.target.value)} aria-label="Version to play">
        {groups.map((g) =>
          grouped ? (
            <optgroup key={g.edition ?? ''} label={editionName(g.edition)}>
              {g.versions.map((v) => <option key={v.fileId} value={v.fileId}>{versionText(v)}</option>)}
            </optgroup>
          ) : (
            g.versions.map((v) => <option key={v.fileId} value={v.fileId}>{versionText(v)}</option>)
          ),
        )}
      </select>
    </label>
  );
}

function PlaylistMenu({ titleId }: { titleId: string }) {
  const { data } = usePlaylists();
  const { add, create } = usePlaylistActions();
  return (
    <Menu
      heading="Add to playlist"
      placement="bottom"
      align="start"
      items={[
        ...(data ?? []).map((p) => ({ key: p.id, label: p.name, hint: `${p.count}`, onSelect: () => add.mutate({ id: p.id, titleIds: [titleId] }) })),
        { key: 'new', label: 'New playlist…', onSelect: () => { const name = window.prompt('Playlist name'); if (name?.trim()) create.mutate({ name: name.trim(), titleIds: [titleId] }); } },
      ]}
      button={({ props }) => <button type="button" className="btn focusable" {...props}><IconList size={20} />Playlist</button>}
    />
  );
}

export default function Title() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const location = useLocation();
  const { data: t, isError, error } = useTitle(id);
  const { data: status } = useStatus();
  const watchedMut = useMarkWatched(id);
  const { mutateAsync: sendWatched } = watchedMut;
  const watchedUi = useWatchedToggle(!!t && (!!t.watched || (t.kind === 'movie' && (t.progress ?? 0) >= 0.95)), sendWatched);
  const watchlistMut = useToggleWatchlist();
  const favoriteMut = useToggleFavorite();
  const rateMut = useRate();
  const disliked = t?.userRating != null && t.userRating <= DISLIKE_RATING;
  const isAdmin = !!useAuth().user?.admin;
  usePageTitle(t?.title);

  const seasons: TitleCard[] = useMemo(() => t?.seasons ?? [], [t]);
  const [seasonId, setSeasonId] = usePageState<string | null>('season', null);
  const [shown, setShown] = usePageState('shown', PAGE);
  const [startOverride, setStartOverride] = useState<number | null>(null);
  const [pickedFile, setPickedFile] = usePageState<string | null>('file', null);
  const [trailer, setTrailer] = useState<Trailer | null>(null);
  const [trailerLoading, setTrailerLoading] = useState(false);
  const [trailerMissing, setTrailerMissing] = useState(false);
  // TMDB's trailer when the title has one, else the server finds one (TMDB again, then YouTube).
  const openTrailer = async () => {
    const known = t?.trailers?.[0];
    if (known) { setTrailer(known); return; }
    setTrailerLoading(true);
    try {
      setTrailer(await api.get<Trailer>(`/titles/${id}/trailer`));
    } catch {
      setTrailerMissing(true);
    } finally {
      setTrailerLoading(false);
    }
  };
  const [missingSeason, setMissingSeason] = useState<number | null>(null);

  // Default to the season holding the next-up episode.
  const defaultSeason = useMemo(() => {
    if (!t || seasons.length === 0) return null;
    const n = t.next?.seasonNumber;
    const idx = n != null ? seasons.findIndex((s, i) => seasonNumberOf(s, i) === n) : -1;
    return seasons[idx >= 0 ? idx : 0].id;
  }, [t, seasons]);
  const activeSeason = missingSeason != null ? null : seasonId ?? defaultSeason;
  // A season page lists its own episodes; a show lists the chosen season's.
  const episodesOf = t?.kind === 'season' ? id : t?.kind === 'show' ? (missingSeason != null ? undefined : activeSeason ?? (seasons.length === 0 ? id : undefined)) : undefined;
  const eps = useChildren<EpisodeCard>(episodesOf);
  // Aired episodes and seasons the library lacks (needs requests set up and a profile that can request).
  const reqStatus = useRequestsStatus();
  const missingQ = useMissing(id, t?.kind === 'show' && !!reqStatus.data?.enabled && !!reqStatus.data.canRequest);
  const missing = missingQ.data;

  // Opening the page prepares the file Play will start (the server debounces and only asks idle
  // sources), so pressing Play starts at once.
  useEffect(() => {
    if (id) api.post(`/titles/${id}/warm`).catch(() => {});
  }, [id]);
  // Another season starts from its first page of episodes. Not on the first draw, so coming Back
  // to a page keeps how many episodes were showing.
  const shownFor = useRef(episodesOf);
  useEffect(() => {
    if (shownFor.current === episodesOf) return;
    shownFor.current = episodesOf;
    setShown(PAGE);
    setStartOverride(null);
  }, [episodesOf, setShown]);
  useEffect(() => {
    if (location.hash === '#episodes' && eps.data) document.getElementById('episodes')?.scrollIntoView({ block: 'start' });
  }, [location.hash, eps.data]);

  if (isError) {
    return (
      <div className="page-error" role="alert">
        <BackLink />
        <p>{(error as Error).message || "Couldn't load this title."}</p>
      </div>
    );
  }

  if (!t) {
    return (
      <div className="title-page" aria-busy="true">
        <aside className="tp-side">
          <BackLink />
          <Skel className="tp-poster" />
          <Skel className="skel-text" style={{ width: 200, height: 18 }} />
        </aside>
        <div className="tp-main">
          <Skel className="tp-h1-sk" />
          <Skel className="skel-text tp-line-sk" />
          <Skel className="skel-text tp-line-sk tp-line-sk-2" />
          <div className="tp-actions"><Skel className="tp-btn-sk" /><Skel className="tp-btn-sk tp-btn-sk-2" /></div>
        </div>
      </div>
    );
  }

  const isMovie = t.kind === 'movie';
  const versions = t.versions ?? [];
  const multi = versions.length > 1;
  const fileId = multi ? (versions.some((v) => v.fileId === pickedFile) ? pickedFile : defaultVersion(versions)?.fileId) ?? null : null;
  const next = t.next;
  const playId = next?.id ?? t.id;
  const resumeLabel = next ? `${next.positionMs ? 'Resume' : 'Play'} ${next.code}` : (t.progress ?? 0) > 0 ? 'Resume' : 'Play';
  const shuffle = async () => {
    // A server-side queue over the whole show, in random order.
    const q = await createQueue({ titleId: id, shuffle: true });
    const first = q.items[q.index];
    if (first) navigate(`/play/${first.id}?queue=${q.id}`, { state: { t0: performance.now() } });
  };
  const certification = pickCertification(t.certifications, browserRegion());
  const meta1 = [t.genres.slice(0, 3).join(', '), yearRange(t.firstAired, t.lastAired, t.year), certification, t.seasonCount ? plural(t.seasonCount, 'season') : '', isMovie ? fmtDuration(t.runtimeMs) : '']
    .filter(Boolean)
    .join(' · ');
  // "Indexed" is server housekeeping, not something viewers need to read.
  const meta2 = t.episodeCount != null ? plural(t.episodeCount, 'episode') : '';
  const epList = eps.data ?? [];
  // Long absolute-numbered lists open around the next-up episode instead of at E1.
  const nextIdx = next ? epList.findIndex((e) => e.id === next.id) : -1;
  const start = startOverride ?? (nextIdx >= PAGE ? Math.max(0, nextIdx - 3) : 0);
  const windowed = epList.slice(start, start + shown);
  // Seasons TMDB has aired episodes for that the library has no season of.
  const haveNumbers = new Set(seasons.map((s, i) => seasonNumberOf(s, i)));
  const absentSeasons = (t.kind === 'show' && missing ? missing.seasons.filter((s) => s.wholeSeasonMissing && !haveNumbers.has(s.number)) : []);
  const shownMissing = absentSeasons.find((s) => s.number === missingSeason);
  // Seasons not out yet (or not even announced, for a show still running): requestable ahead.
  const comingSeasons = t.kind === 'show' && missing ? (missing.upcomingSeasons ?? []).filter((s) => !haveNumbers.has(s.number)) : [];
  const shownComing = comingSeasons.find((s) => s.number === missingSeason);
  // The chosen season's missing aired episodes, slotted in order among the listed ones.
  const activeIdx = seasons.findIndex((s) => s.id === activeSeason);
  const activeNumber = t.kind === 'show' && activeIdx >= 0 ? seasonNumberOf(seasons[activeIdx], activeIdx) : null;
  const wrongLanguageTargets: WrongLanguageTarget[] =
    t.kind === 'movie' ? [{ id: t.id, label: 'this film' }]
    : t.kind === 'episode' ? [{ id: t.id, label: 'this episode' }]
    : t.kind === 'season' ? [{ id: t.id, label: 'this season' }]
    : [
      ...(activeSeason && activeNumber != null ? [{ id: activeSeason, label: `season ${activeNumber}` }] : []),
      { id: t.id, label: 'the whole show' },
    ];
  const gaps = missing && activeNumber != null ? missing.seasons.find((s) => s.number === activeNumber)?.missing ?? [] : [];
  const lo = start === 0 ? -Infinity : windowed[0]?.episodeNumber ?? -Infinity;
  const hi = start + shown >= epList.length ? Infinity : windowed[windowed.length - 1]?.episodeNumber ?? Infinity;
  type Row = { n: number; ep?: EpisodeCard; gap?: (typeof gaps)[number] };
  const rows: Row[] = [
    ...windowed.map((e, i) => ({ n: e.episodeNumber ?? start + i + 1, ep: e })),
    ...gaps.filter((g) => g.episode > lo && g.episode < hi).map((g) => ({ n: g.episode, gap: g })),
  ].sort((a, b) => a.n - b.n);

  return (
    <div className="title-view">
      <TitleBackdrop art={t.art} />
      <div className="tp-back-float"><BackLink /><ShareButton kind="title" id={t.id} name={t.title} className="tp-share-float" /></div>
    <div className="title-page tp-sheet glass-thick">
      <aside className="tp-side">
        <BackLink />
        <Art art={t.art} variant="poster" title={t.title} className="tp-poster" titleClassName="tp-poster-title" width={600} />
        <div className="tags">
          <Badge badge={t.badge} className="tag-badge" />
          {t.tags.map((x) => <span key={x} className="tag">{x}</span>)}
        </div>
        <div className="tp-meta">
          {meta1 && <span>{meta1}</span>}
          {meta2 && <span>{meta2}</span>}
        </div>
      </aside>

      <div className="tp-main">
        <StopNotice />
        {t.logo ? (
          <h1 className="tp-h1 tp-h1-logo"><img src={mediaUrl(t.logo) ?? ''} alt={t.title} /></h1>
        ) : (
          <h1 className="tp-h1">{t.title}</h1>
        )}
        {t.originalTitle && t.originalTitle !== t.title && <p className="tp-original">{t.originalTitle}</p>}
        {t.facts?.tagline && <p className="tp-tagline">{t.facts.tagline}</p>}
        <RatingsBar ratings={t.ratings} />
        <RichText blocks={t.overviewRich} fallback={t.overview} className="tp-overview" />
        <CrewLine crew={t.crew ?? []} />
        {t.collection && <p className="tp-collection">Part of the <Link to={`/collections/${t.collection.id}`}>{t.collection.name}</Link></p>}
        {(t.kind === 'movie' || t.kind === 'show') && <LibraryRequestStrip titleId={t.id} enabled={!!reqStatus.data?.enabled} />}
        <p className="tp-note" role="status" aria-live="polite">{watchedUi.note}</p>
        <div className="tp-actions">
          {t.playable && (
            <PlayLink id={playId} fileId={t.kind === 'show' ? null : fileId} className="btn btn-primary focusable"><IconPlay size={22} />{resumeLabel}</PlayLink>
          )}
          <WatchedButton watched={watchedUi.watched} onClick={watchedUi.toggle} all={!isMovie} />
          {(isMovie || t.kind === 'show') && (
            <button type="button" className="btn focusable" disabled={trailerLoading || trailerMissing} onClick={() => void openTrailer()}>
              <IconPlay size={20} />{trailerLoading ? 'Finding trailer…' : trailerMissing ? 'No trailer found' : 'Trailer'}
            </button>
          )}
          <ShareButton kind="title" id={t.id} name={t.title} className="tp-share-row" />
          <button type="button" className="btn btn-icon focusable" aria-pressed={!!t.inWatchlist} aria-label={t.inWatchlist ? 'On your watchlist' : 'Add to watchlist'} title={t.inWatchlist ? 'On your watchlist' : 'Watchlist'} onClick={() => watchlistMut.mutate({ id, on: !t.inWatchlist })}>
            {t.inWatchlist ? <IconCheck size={20} /> : <IconPlus size={20} />}
          </button>
          <button type="button" className="btn btn-icon focusable" aria-pressed={!!t.favorite} aria-label={t.favorite ? 'Loved' : 'Love this'} title={t.favorite ? 'Loved' : 'Love this'} onClick={() => {
            if (!t.favorite && disliked) rateMut.mutate({ id, rating: null });
            favoriteMut.mutate({ id, on: !t.favorite });
          }}>
            <IconHeart size={20} />
          </button>
          {(isMovie || t.kind === 'show') && (
            <button type="button" className="btn btn-icon focusable" aria-pressed={disliked} aria-label={disliked ? "Not for you: Tachyon won't suggest it" : 'Not for me'} title={disliked ? "Not for you: Tachyon won't suggest it or things like it" : 'Not for me'} onClick={() => {
              if (disliked) {
                rateMut.mutate({ id, rating: null });
              } else {
                rateMut.mutate({ id, rating: DISLIKE_RATING });
                if (t.favorite) favoriteMut.mutate({ id, on: false });
              }
            }}>
              <IconThumbDown size={20} />
            </button>
          )}
          {t.playable && (isMovie || t.kind === 'episode' || next) && (
            <DownloadButton
              iconOnly
              key={isMovie || t.kind === 'episode' ? t.id : next!.id}
              titleId={isMovie || t.kind === 'episode' ? t.id : next!.id}
              durationMs={isMovie || t.kind === 'episode' ? t.runtimeMs : next!.durationMs}
              fileId={isMovie ? fileId : null}
              originalBytes={isMovie ? (versions.find((v) => v.fileId === fileId) ?? defaultVersion(versions))?.size ?? null : null}
            />
          )}
          <MoreActions>
            {!isMovie && <button type="button" className="btn focusable" onClick={() => void shuffle()} disabled={epList.length === 0}><IconShuffle size={20} />Shuffle</button>}
            {multi && fileId && <VersionPicker versions={versions} value={fileId} onChange={setPickedFile} />}
            {t.playable && (isMovie || t.kind === 'episode') && <MoreWays titleId={t.id} versions={versions} more={t.moreVersions ?? []} />}
            {t.playable && <TestConnectionButton titleId={id} />}
            <PlaylistMenu titleId={id} />
            <div className="more-rate"><span>Your rating</span><Stars value={t.userRating} onRate={(r) => rateMut.mutate({ id, rating: r })} /></div>
            {t.playable && <WrongLanguage targets={wrongLanguageTargets} />}
            <ReportIssue targets={wrongLanguageTargets.map((x) => ({ id: x.id, label: x.label.replace(/^\w/, (c) => c.toUpperCase()) }))} />
            {isAdmin && isMovie && multi && fileId && (
              <Suspense fallback={null}>
                <SplitVersion fileId={fileId} />
              </Suspense>
            )}
            {isAdmin && t.playable && (
              <Suspense fallback={null}>
                <CopyToLocal titleId={id} kind={t.kind} title={t.title} season={t.kind === 'show' ? seasons.find((s) => s.id === activeSeason) : undefined} versionId={isMovie || t.kind === 'episode' ? fileId : null} />
              </Suspense>
            )}
            {isAdmin && (
              <Suspense fallback={null}>
                <TitleTools id={id} kind={t.kind} />
              </Suspense>
            )}
          </MoreActions>
        </div>

        {isAdmin && (t.kind === 'movie' || t.kind === 'show') && (
          <Suspense fallback={null}>
            <LanguageNotice id={id} kind={t.kind} />
          </Suspense>
        )}

        {t.kind === 'show' && missing && <MissingSummary report={missing} />}

        {(t.kind === 'episode' || (t.kind === 'show' && next)) && <RecapCard episodeId={t.kind === 'episode' ? t.id : next?.id} code={t.kind === 'episode' ? undefined : next?.code} />}

        {(seasons.length > 0 || absentSeasons.length > 0 || comingSeasons.length > 0) && (
          <div className="seasons" role="group" aria-label="Season">
            <span className="seasons-label" aria-hidden="true">Season</span>
            <div className="season-pills">
              {seasons.map((s, i) => (
                <button key={s.id} type="button" className={`pill focusable ${s.id === activeSeason ? 'is-on' : ''}`} aria-pressed={s.id === activeSeason} aria-label={s.title} onClick={() => { setMissingSeason(null); setSeasonId(s.id); }}>
                  {seasonNumberOf(s, i)}
                </button>
              ))}
              {absentSeasons.map((s) => (
                <button key={`missing-${s.number}`} type="button" className={`pill is-missing focusable ${missingSeason === s.number ? 'is-on' : ''}`} aria-pressed={missingSeason === s.number} aria-label={`Season ${s.number}, not in your library`} onClick={() => setMissingSeason(s.number)}>
                  {s.number}
                </button>
              ))}
              {comingSeasons.map((s) => (
                <button key={`coming-${s.number}`} type="button" className={`pill is-missing is-coming focusable ${missingSeason === s.number ? 'is-on' : ''}`} aria-pressed={missingSeason === s.number} aria-label={`Season ${s.number}, not out yet`} onClick={() => setMissingSeason(s.number)}>
                  {s.number}
                </button>
              ))}
            </div>
          </div>
        )}

        {shownMissing && missing && <MissingSeasonPanel report={missing} season={shownMissing} />}
        {shownComing && missing && <UpcomingSeasonPanel report={missing} season={shownComing} />}

        {!isMovie && !shownMissing && !shownComing && (
          <div id="episodes" className="episodes">
            {eps.isLoading || (!eps.data && !eps.isError) ? (
              <EpisodeSkeletons />
            ) : eps.isError ? (
              <p className="empty" role="alert">Couldn't load episodes.</p>
            ) : (
              <>
                {start > 0 && (
                  <button type="button" className="btn focusable more-btn more-btn-top" onClick={() => setStartOverride(Math.max(0, start - PAGE))}>
                    Show earlier ({start.toLocaleString('en-US')} before)
                  </button>
                )}
                <ul className="eps">
                  {rows.map((r) => (r.ep ? <EpisodeRow key={r.ep.id} ep={r.ep} current={r.ep.id === next?.id} readyMs={status?.medianStartMs ?? 100} /> : <MissingEpisodeRow key={`gap-${r.n}`} report={missing!} season={activeNumber!} ep={r.gap!} />))}
                </ul>
                {epList.length > start + shown && (
                  <button type="button" className="btn focusable more-btn" onClick={() => setShown((n) => n + PAGE)}>
                    Show more ({(epList.length - start - shown).toLocaleString('en-US')} left)
                  </button>
                )}
                {epList.length === 0 && <p className="empty">No episodes in this season.</p>}
              </>
            )}
          </div>
        )}

        <CastRow cast={t.cast ?? []} />
        <FactsBlock facts={t.facts} />
        <KeywordChips keywords={t.keywords ?? []} />
        <MoreLikeThis items={t.moreLikeThis ?? []} />
      </div>
      {trailer && <TrailerModal keyId={trailer.key} title={t.title} onClose={() => setTrailer(null)} />}
    </div>
    </div>
  );
}

/** The title's backdrop, full bleed behind the sheet, and the ambient tint for the whole page. */
function TitleBackdrop({ art }: { art: ArtT }) {
  const [ok, setOk] = useState(false);
  // TV: a layer as dark as this art needs for the white text and episodes on it to read
  const [scrim, setScrim] = useState(SCRIM_MAX);
  const src = mediaUrl(art.backdrop ?? art.poster, 1920);
  useAmbient(art.backdrop ?? art.poster, art.bg);
  const crop = useCropFocus(art.backdrop ? art.backdropFocus : undefined);
  return (
    <div className="tp-backdrop" aria-hidden="true">
      {src && (
        <img
          ref={crop.ref}
          src={src}
          alt=""
          className={ok ? 'is-loaded' : ''}
          style={crop.style}
          onLoad={(e) => {
            setOk(true);
            crop.onLoad();
            setScrim(scrimForImage(e.currentTarget));
          }}
        />
      )}
      <div className="tp-scrim" style={{ opacity: scrim }} />
    </div>
  );
}
