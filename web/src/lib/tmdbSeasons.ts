import { isRequested, type MissingEpisode, type MissingReport } from '../api/requests';

export interface SeasonState {
  /** The season, or all of the show, is already asked for. */
  requested: boolean;
  /** The episodes the server lists for it (none until it has loaded). */
  episodes: MissingEpisode[];
}

/** Where one season of a show the library lacks stands: asked for or not, and its episodes. */
export function seasonState(report: MissingReport | undefined, season: number): SeasonState {
  if (!report) return { requested: false, episodes: [] };
  return { requested: isRequested(report.requested, season), episodes: report.seasons.find((s) => s.number === season)?.missing ?? [] };
}

/** The season's name, or "Season 2" when TMDB gave none. */
export const seasonLabel = (s: { number: number; name: string | null }) => s.name?.trim() || `Season ${s.number}`;
