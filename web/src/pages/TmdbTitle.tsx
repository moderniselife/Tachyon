import '../styles/missing.css';
import '../styles/tmdb.css';
import { useEffect, useMemo, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { chartTrailer, useSetWanted, useWanted } from '../api/charts';
import { ApiError, mediaUrl } from '../api/client';
import { isRequested, missingParts, useCreateRequest, useRequestsStatus, useShowSeasons, useTitleRequests, type MissingReport } from '../api/requests';
import { tmdbHref, useTmdbTitle, type TmdbSeason, type TmdbTitle } from '../api/tmdb';
import type { Credit } from '../api/types';
import { useAmbient } from '../components/Ambient';
import { Row } from '../components/Cards';
import { IconBack, IconCheck, IconChevronDown, IconChevronRight, IconPlay, IconPlus, IconStar } from '../components/Icons';
import { MissingEpisodeRow } from '../components/Missing';
import { RequestStrip } from '../components/RequestStrip';
import { Skel } from '../components/Skeleton';
import { CastRow, CrewLine, FactsBlock, KeywordChips } from '../components/TitleExtras';
import { TrailerModal } from '../components/TrailerModal';
import { fmtDuration, plural } from '../lib/format';
import { browserRegion, pickCertification } from '../lib/titleFacts';
import { seasonLabel, seasonState } from '../lib/tmdbSeasons';
import { lifecycleLabel } from '../lib/requestFlow';
import { usePageTitle } from '../lib/usePageTitle';

const errorText = (e: unknown, fallback: string) => (e instanceof ApiError ? e.message : fallback);

function BackLink() {
  const navigate = useNavigate();
  const location = useLocation();
  return location.key !== 'default' ? (
    <button type="button" className="back-link focusable" onClick={() => navigate(-1)}><IconBack size={20} />Back</button>
  ) : (
    <Link to="/" className="back-link focusable"><IconBack size={20} />Home</Link>
  );
}

const asCredit = (p: TmdbTitle['cast'][number]): Credit => ({ personId: null, name: p.name, photo: p.photo ?? null, character: p.character ?? null, job: p.job ?? null });

/** One season of a show: its name and Request button, and the episodes (each requestable) when opened. */
function SeasonItem({ season, report, loading, canRequest, tmdbId }: { season: TmdbSeason; report?: MissingReport; loading: boolean; canRequest: boolean; tmdbId: number }) {
  const [open, setOpen] = useState(false);
  const create = useCreateRequest();
  const state = seasonState(report, season.number);
  const requested = create.isSuccess || state.requested;
  const poster = mediaUrl(season.poster ?? null, 160);
  const meta = [plural(season.episodeCount, 'episode'), season.airDate ? new Date(season.airDate).getFullYear() : ''].filter(Boolean).join(' · ');
  const panelId = `season-${season.number}`;
  return (
    <li className="tmdb-season">
      <div className="tmdb-season-head">
        <button type="button" className="tmdb-season-toggle focusable" aria-expanded={open} aria-controls={panelId} disabled={!canRequest} onClick={() => setOpen((v) => !v)}>
          <span className="tmdb-season-poster" aria-hidden="true">{poster && <img src={poster} alt="" loading="lazy" />}</span>
          <span className="tmdb-season-text">
            <strong>{seasonLabel(season)}</strong>
            <span>{meta}</span>
          </span>
          {canRequest && (open ? <IconChevronDown size={18} /> : <IconChevronRight size={18} />)}
        </button>
        {canRequest && (requested ? (
          <span className="chip is-static missing-chip">Requested</span>
        ) : (
          <button type="button" className="btn btn-sm focusable" disabled={create.isPending} aria-label={`Request ${seasonLabel(season)}`} onClick={() => create.mutate({ mediaType: 'tv', tmdbId, seasons: [season.number] })}>
            {create.isPending ? 'Requesting…' : 'Request season'}
          </button>
        ))}
      </div>
      {create.isError && <p className="req-error" role="alert">{errorText(create.error, 'Request failed.')}</p>}
      {open && canRequest && (
        <div id={panelId} className="tmdb-season-body">
          {season.overview && <p className="tmdb-season-overview">{season.overview}</p>}
          {loading && <p className="req-meta">Loading episodes…</p>}
          {!loading && !report && <p className="req-error" role="alert">Couldn’t load the episodes.</p>}
          {report && state.episodes.length === 0 && <p className="req-meta">No episode list for this season yet.</p>}
          {report && state.episodes.length > 0 && (
            <ul className="eps">{state.episodes.map((ep) => <MissingEpisodeRow key={ep.episode} report={report} season={season.number} ep={ep} />)}</ul>
          )}
        </div>
      )}
    </li>
  );
}

function Seasons({ t, report, loading, canRequest }: { t: TmdbTitle; report?: MissingReport; loading: boolean; canRequest: boolean }) {
  const create = useCreateRequest();
  if (t.seasons.length === 0) return null;
  const parts = report ? missingParts(report) : { seasons: [], episodes: [] };
  const open = parts.seasons.length + parts.episodes.length > 0;
  const allDone = create.isSuccess || (!!report && !open);
  return (
    <section className="tmdb-seasons" aria-labelledby="tmdb-seasons-title">
      <div className="tmdb-seasons-head">
        <h2 id="tmdb-seasons-title" className="row-title">Seasons</h2>
        {canRequest && (allDone ? (
          <span className="chip is-static missing-chip">All requested</span>
        ) : (
          <button
            type="button"
            className="btn btn-primary btn-sm focusable"
            disabled={create.isPending || !report}
            onClick={() => create.mutate({ mediaType: 'tv', tmdbId: t.tmdbId, seasons: parts.seasons.length ? parts.seasons : undefined, episodes: parts.episodes.length ? parts.episodes : undefined })}
          >
            {create.isPending ? 'Requesting…' : 'Request all'}
          </button>
        ))}
      </div>
      {create.isError && <p className="req-error" role="alert">{errorText(create.error, 'Request failed.')}</p>}
      <ul className="tmdb-season-list">
        {t.seasons.map((s) => <SeasonItem key={s.number} season={s} report={report} loading={loading} canRequest={canRequest} tmdbId={t.tmdbId} />)}
      </ul>
    </section>
  );
}

function TmdbRelated({ items }: { items: TmdbTitle['moreLikeThis'] }) {
  if (items.length === 0) return null;
  return (
    <Row title="More like this" id="more-like-this">
      {items.map((m) => {
        const poster = mediaUrl(m.poster, 400);
        return (
          <Link key={`${m.mediaType}-${m.tmdbId}`} to={m.titleId ? `/title/${m.titleId}` : tmdbHref(m.mediaType, m.tmdbId)} className="chart-card focusable" aria-label={`${m.title}${m.year ? `, ${m.year}` : ''}${m.titleId ? '' : ', not in your library yet'}`}>
            <span className="chart-poster">
              {poster ? <img src={poster} alt="" loading="lazy" /> : <span className="chart-noart">{m.title}</span>}
              {!m.titleId && <span className="chart-badge">Not here yet</span>}
            </span>
          </Link>
        );
      })}
    </Row>
  );
}

function Backdrop({ src }: { src: string | null }) {
  const [ok, setOk] = useState(false);
  const url = mediaUrl(src, 1920);
  useAmbient(src, null);
  return (
    <div className="tp-backdrop" aria-hidden="true">
      {url && <img src={url} alt="" className={ok ? 'is-loaded' : ''} onLoad={() => setOk(true)} />}
    </div>
  );
}

/** A title the library doesn't have: the full page, with Request, Trailer, My List and (for a show) every season. */
export default function TmdbTitle() {
  const { media, id } = useParams();
  const navigate = useNavigate();
  const { data: t, isError, error } = useTmdbTitle(media, id);
  usePageTitle(t?.title);

  // The library has it after all: the normal page.
  useEffect(() => {
    if (t?.titleId) navigate(`/title/${t.titleId}`, { replace: true });
  }, [t?.titleId, navigate]);

  const reqs = useRequestsStatus();
  const canRequest = !!reqs.data?.enabled && !!reqs.data.canRequest;
  const show = t?.mediaType === 'tv';
  const open = useTitleRequests(t?.mediaType ?? 'movie', t?.tmdbId, !!t && !!reqs.data?.enabled);
  const seasons = useShowSeasons(t?.tmdbId ?? 0, !!t && show && canRequest);
  const create = useCreateRequest();
  const wanted = useWanted(!!t);
  const list = useSetWanted();
  const [listed, setListed] = useState<boolean | undefined>(undefined);
  const [trailer, setTrailer] = useState<string | null>(null);
  const [trailerState, setTrailerState] = useState<'idle' | 'loading' | 'none'>('idle');
  const region = useMemo(() => browserRegion(), []);

  if (isError) {
    return (
      <div className="page-error" role="alert">
        <BackLink />
        <p>{error instanceof ApiError && error.status === 404 ? 'TMDB doesn’t have this title.' : error instanceof ApiError && error.status === 503 ? 'TMDB isn’t set up on this server.' : 'Couldn’t load this title.'}</p>
      </div>
    );
  }
  if (!t || t.titleId) {
    return (
      <div className="title-page" aria-busy="true">
        <aside className="tp-side">
          <BackLink />
          <Skel className="tp-poster" />
        </aside>
        <div className="tp-main">
          <Skel className="tp-h1-sk" />
          <Skel className="skel-text tp-line-sk" />
          <div className="tp-actions"><Skel className="tp-btn-sk" /><Skel className="tp-btn-sk tp-btn-sk-2" /></div>
        </div>
      </div>
    );
  }

  const onList = listed ?? !!wanted.data?.items.some((w) => w.mediaType === t.mediaType && w.tmdbId === t.tmdbId);
  const toggleList = () => {
    const on = !onList;
    setListed(on);
    list.mutate({ item: { mediaType: t.mediaType, tmdbId: t.tmdbId, title: t.title, year: t.year, poster: t.poster }, on }, { onError: () => setListed(!on) });
  };
  const requestedAll = show ? create.isSuccess || !!seasons.data?.requested.all || (open.data?.items ?? []).some((r) => !r.seasons?.length && !r.episodes?.length) : create.isSuccess || (open.data?.items.length ?? 0) > 0;
  const partlyRequested = show && !requestedAll && !!seasons.data && t.seasons.some((s) => isRequested(seasons.data!.requested, s.number));
  const playTrailer = () => {
    const known = t.trailers[0];
    if (known) return setTrailer(known.key);
    setTrailerState('loading');
    chartTrailer(t).then((r) => { setTrailer(r.key); setTrailerState('idle'); }, () => setTrailerState('none'));
  };
  const certification = pickCertification(t.certifications, region);
  const rating = t.ratings?.tmdb ?? t.rating;
  const meta = [t.genres.slice(0, 3).join(', '), t.year ? String(t.year) : '', certification, show ? [t.seasonCount ? plural(t.seasonCount, 'season') : '', t.episodeCount ? plural(t.episodeCount, 'episode') : ''].filter(Boolean).join(', ') : fmtDuration(t.runtimeMs)].filter(Boolean).join(' · ');
  const poster = mediaUrl(t.poster, 600);
  const logo = mediaUrl(t.logo ?? null);
  const wholeOpen = (open.data?.items ?? []).filter((r) => r.status !== 'declined' && !r.seasons?.length && !r.episodes?.length);
  const openNow = wholeOpen.find((r) => r.mine) ?? wholeOpen[0];
  const status = requestedAll ? (openNow ? lifecycleLabel[openNow.lifecycle] : 'Requested: you’ll be told when it’s ready') : partlyRequested ? 'Some seasons requested' : onList ? 'On your list: you’ll be told when it’s here' : 'Not in your library yet';

  return (
    <div className="title-view">
      <Backdrop src={t.backdrop ?? t.poster} />
      <div className="tp-back-float"><BackLink /></div>
      <div className="title-page tp-sheet glass-thick">
        <aside className="tp-side">
          <BackLink />
          <div className="tp-poster tmdb-poster">{poster ? <img src={poster} alt={`Poster for ${t.title}`} /> : <span className="tp-poster-title">{t.title}</span>}</div>
          <div className="tp-meta">
            {meta && <span>{meta}</span>}
          </div>
        </aside>

        <div className="tp-main">
          {logo ? <h1 className="tp-h1 tp-h1-logo"><img src={logo} alt={t.title} /></h1> : <h1 className="tp-h1">{t.title}</h1>}
          {t.originalTitle && t.originalTitle !== t.title && <p className="tp-original">{t.originalTitle}</p>}
          {t.facts?.tagline && <p className="tp-tagline">{t.facts.tagline}</p>}
          <p className="tmdb-line">
            <span className="dot-label"><i style={{ background: requestedAll || onList ? 'var(--ready)' : 'var(--wait)' }} />{status}</span>
            {rating != null && rating > 0 && <span className="tmdb-rating" title="TMDB rating"><IconStar size={15} />{rating.toFixed(1)}<small>/10</small></span>}
          </p>
          {t.overview && <p className="tp-overview">{t.overview}</p>}
          <CrewLine crew={t.crew.map(asCredit)} />

          {reqs.data?.enabled && <RequestStrip mediaType={t.mediaType} tmdbId={t.tmdbId} enabled />}
          <div className="tp-actions">
            {canRequest && (
              <button type="button" className="btn btn-primary focusable" disabled={requestedAll || create.isPending} onClick={() => create.mutate({ mediaType: t.mediaType, tmdbId: t.tmdbId })} autoFocus>
                {requestedAll ? <IconCheck size={20} /> : <IconPlus size={20} />}
                {create.isPending ? 'Requesting…' : requestedAll ? 'Requested' : show ? 'Request all seasons' : 'Request'}
              </button>
            )}
            <button type="button" className="btn focusable" disabled={trailerState !== 'idle'} onClick={playTrailer} autoFocus={!canRequest}>
              <IconPlay size={20} />{trailerState === 'loading' ? 'Finding trailer…' : trailerState === 'none' ? 'No trailer found' : 'Trailer'}
            </button>
            <button type="button" className="btn focusable" aria-pressed={onList} disabled={list.isPending} onClick={toggleList}>
              {onList ? <IconCheck size={20} /> : <IconPlus size={20} />}My List
            </button>
          </div>
          {create.isError && <p className="req-error" role="alert">{errorText(create.error, 'The request didn’t go through.')}</p>}
          {list.isError && <p className="req-error" role="alert">{errorText(list.error, 'Your list didn’t change.')}</p>}
          {reqs.data && !reqs.data.enabled && <p className="req-meta">Requests aren’t set up on this server: ask the admin to add it.</p>}
          {reqs.data?.enabled && !reqs.data.canRequest && <p className="req-meta">This profile can browse but can’t request.</p>}
          {!requestedAll && !onList && <p className="req-meta">Add it to My List and you’ll get a notification when it arrives.</p>}

          {show && <Seasons t={t} report={seasons.data} loading={seasons.isPending && seasons.fetchStatus !== 'idle'} canRequest={canRequest} />}
          <CastRow cast={t.cast.map(asCredit)} />
          <FactsBlock facts={t.facts ?? { tmdbId: t.tmdbId }} />
          <KeywordChips keywords={t.keywords ?? []} />
          <TmdbRelated items={t.moreLikeThis} />
        </div>
        {trailer && <TrailerModal keyId={trailer} title={t.title} onClose={() => setTrailer(null)} />}
      </div>
    </div>
  );
}
