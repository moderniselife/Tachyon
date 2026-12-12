import '../styles/missing.css';
import { useState } from 'react';
import { ApiError } from '../api/client';
import { foreignMissingNote, isRequested, missingParts, useCreateRequest, type MissingEpisode, type MissingReport, type MissingSeason, type UpcomingSeason } from '../api/requests';
import { plural } from '../lib/format';

const pad = (n: number) => (n < 10 ? `0${n}` : String(n));

function errorText(e: unknown): string {
  return e instanceof ApiError ? e.message : 'Request failed.';
}

/** A missing aired episode, dimmed, in the episode list. */
export function MissingEpisodeRow({ report, season, ep }: { report: MissingReport; season: number; ep: MissingEpisode }) {
  const create = useCreateRequest();
  const requested = create.isSuccess || isRequested(report.requested, season, ep.episode);
  return (
    <li className="ep ep-missing">
      <span className="ep-thumb ep-thumb-missing" aria-hidden="true">{ep.still ? <img src={ep.still} alt="" loading="lazy" /> : null}</span>
      <div className="ep-text">
        <span className="ep-code">{`S${pad(season)} E${pad(ep.episode)}`}{ep.airDate ? ` · ${new Date(ep.airDate).toLocaleDateString()}` : ''}</span>
        <span className="ep-title">{ep.name ?? `Episode ${ep.episode}`}</span>
        <span className="ep-blurb">{create.isError ? errorText(create.error) : (ep.reason ?? 'Not in your library')}</span>
      </div>
      {requested ? (
        <span className="chip is-static missing-chip">Requested</span>
      ) : (
        <button
          type="button"
          className="btn btn-sm focusable"
          disabled={create.isPending}
          aria-label={`Request season ${season} episode ${ep.episode}`}
          onClick={() => create.mutate({ mediaType: 'tv', tmdbId: report.tmdbId, episodes: [{ season, episode: ep.episode }] })}
        >
          {create.isPending ? 'Requesting…' : 'Request'}
        </button>
      )}
    </li>
  );
}

/** What is shown in place of the episode list for a season the library has none of. */
export function MissingSeasonPanel({ report, season }: { report: MissingReport; season: MissingSeason }) {
  const create = useCreateRequest();
  const requested = create.isSuccess || isRequested(report.requested, season.number);
  return (
    <div className="missing-season">
      <div className="missing-season-head">
        <p>
          <strong>{season.name ?? `Season ${season.number}`}</strong> {season.reason ? `isn’t in your languages (${season.reason.toLowerCase()}).` : 'isn’t in your library.'} {plural(season.episodeCount, 'episode')} {season.episodeCount === 1 ? 'has' : 'have'} aired.
        </p>
        {requested ? (
          <span className="chip is-static missing-chip">Requested</span>
        ) : (
          <button type="button" className="btn btn-primary focusable" disabled={create.isPending} onClick={() => create.mutate({ mediaType: 'tv', tmdbId: report.tmdbId, seasons: [season.number] })}>
            {create.isPending ? 'Requesting…' : 'Request season'}
          </button>
        )}
      </div>
      {create.isError && <p className="req-error" role="alert">{errorText(create.error)}</p>}
      <ul className="eps">
        {season.missing.map((m) => <MissingEpisodeRow key={m.episode} report={report} season={season.number} ep={m} />)}
      </ul>
    </div>
  );
}

/** A season that isn't out yet: request it now, and it is fetched when it airs. */
export function UpcomingSeasonPanel({ report, season }: { report: MissingReport; season: UpcomingSeason }) {
  const create = useCreateRequest();
  const requested = create.isSuccess || isRequested(report.requested, season.number);
  const when = season.airDate
    ? `It starts ${new Date(season.airDate).toLocaleDateString(undefined, { day: 'numeric', month: 'long', year: 'numeric' })}.`
    : season.announced
      ? 'It has no date yet.'
      : 'The show is still running, but this season hasn’t been announced yet.';
  return (
    <div className="missing-season">
      <div className="missing-season-head">
        <p>
          <strong>{season.name ?? `Season ${season.number}`}</strong> isn’t out yet. {when} {requested ? 'Tachyon fetches it as soon as it airs.' : 'Request it now and Tachyon fetches it as soon as it airs.'}
        </p>
        {requested ? (
          <span className="chip is-static missing-chip">Requested</span>
        ) : (
          <button type="button" className="btn btn-primary focusable" disabled={create.isPending} onClick={() => create.mutate({ mediaType: 'tv', tmdbId: report.tmdbId, seasons: [season.number] })}>
            {create.isPending ? 'Requesting…' : `Request season ${season.number}`}
          </button>
        )}
      </div>
      {create.isError && <p className="req-error" role="alert">{errorText(create.error)}</p>}
    </div>
  );
}

/** "Missing: 2 seasons, 7 episodes · Request all", near the title's actions. */
export function MissingSummary({ report }: { report: MissingReport }) {
  const create = useCreateRequest();
  const total = missingParts(report, () => false);
  const all = report.seasons.filter((s) => s.missing.length > 0);
  const wholeSeasons = all.filter((s) => s.wholeSeasonMissing).length;
  const episodes = all.reduce((n, s) => n + (s.wholeSeasonMissing ? 0 : s.missing.length), 0);
  if (all.length === 0 && !report.upcoming) return null;
  const open = total.seasons.length + total.episodes.length > 0;
  const words = [wholeSeasons ? plural(wholeSeasons, 'season') : '', episodes ? plural(episodes, 'episode') : ''].filter(Boolean).join(', ');
  return (
    <p className="missing-line" aria-live="polite">
      {all.length > 0 && (
        <>
          <span>Missing: {words}{foreignMissingNote(report) ? ` (${foreignMissingNote(report)})` : ''}</span>
          {open && !create.isSuccess ? (
            <>
              <span aria-hidden="true"> · </span>
              <button type="button" className="missing-link focusable" disabled={create.isPending} onClick={() => create.mutate({ mediaType: 'tv', tmdbId: report.tmdbId, seasons: total.seasons.length ? total.seasons : undefined, episodes: total.episodes.length ? total.episodes : undefined })}>
                {create.isPending ? 'Requesting…' : 'Request all'}
              </button>
            </>
          ) : (
            <span> · Requested</span>
          )}
        </>
      )}
      {create.isError && <span className="req-error" role="alert"> {errorText(create.error)}</span>}
      {report.upcoming && <span className="missing-next">{all.length > 0 ? ' · ' : ''}Next episode S{pad(report.upcoming.season)} E{pad(report.upcoming.episode)} airs {new Date(report.upcoming.airDate).toLocaleDateString()}</span>}
    </p>
  );
}

/** Seerr-like season checklist for a show that is only partly in the library. */
export function SeasonChecklist({ report }: { report: MissingReport }) {
  const create = useCreateRequest();
  const rows = report.seasons.filter((s) => s.missing.length > 0);
  const open = rows.filter((s) => !isRequested(report.requested, s.number));
  const [picked, setPicked] = useState<number[]>([]);
  if (rows.length === 0) return null;
  const toggle = (n: number) => setPicked((p) => (p.includes(n) ? p.filter((x) => x !== n) : [...p, n]));
  const allOn = open.length > 0 && open.every((s) => picked.includes(s.number));
  const send = () => {
    const chosen = open.filter((s) => picked.includes(s.number));
    const seasons = chosen.filter((s) => s.wholeSeasonMissing).map((s) => s.number);
    const episodes = chosen.filter((s) => !s.wholeSeasonMissing).flatMap((s) => s.missing.map((m) => ({ season: s.number, episode: m.episode })));
    create.mutate({ mediaType: 'tv', tmdbId: report.tmdbId, seasons: seasons.length ? seasons : undefined, episodes: episodes.length ? episodes : undefined }, { onSuccess: () => setPicked([]) });
  };
  return (
    <fieldset className="season-check">
      <legend>Request missing seasons</legend>
      {open.length > 1 && (
        <label className="season-check-row">
          <input type="checkbox" checked={allOn} onChange={() => setPicked(allOn ? [] : open.map((s) => s.number))} />
          <span>Select all</span>
        </label>
      )}
      {rows.map((s) => {
        const requested = isRequested(report.requested, s.number);
        return (
          <label key={s.number} className={`season-check-row ${requested ? 'is-done' : ''}`}>
            <input type="checkbox" disabled={requested} checked={!requested && picked.includes(s.number)} onChange={() => toggle(s.number)} />
            <span>{s.name ?? `Season ${s.number}`}</span>
            <span className="season-check-meta">{s.wholeSeasonMissing ? plural(s.episodeCount, 'episode') : `${s.missing.length} of ${s.episodeCount} missing`}{s.reason ? ` · ${s.reason}` : ''}</span>
            {requested && <span className="chip is-static missing-chip">Requested</span>}
          </label>
        );
      })}
      {create.isError && <p className="req-error" role="alert">{errorText(create.error)}</p>}
      <button type="button" className="btn btn-primary focusable" disabled={picked.length === 0 || create.isPending} onClick={send}>
        {create.isPending ? 'Requesting…' : picked.length > 0 ? `Request ${plural(picked.length, 'season')}` : 'Request selected'}
      </button>
    </fieldset>
  );
}
