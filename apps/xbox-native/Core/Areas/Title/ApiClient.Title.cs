// Calls for the title pages. Ported from apps/android .../data/ApiClient.kt (title, children, setWatched, marks,
// watchlist, favourites, ratings, playlists, issues, missing, requests, tmdbTitle...) and apps/apple TachyonClient.
using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    public partial class ApiClient
    {
        static string Seg(string s) => Uri.EscapeDataString(s ?? "");

        // ---- the page ----

        public Task<TitleDetail> TitleDetailAsync(string id, CancellationToken ct = default(CancellationToken)) =>
            GetAsync<TitleDetail>("/titles/" + Seg(id), null, null, null, ct);

        /// <summary>A show's seasons, a season's episodes.</summary>
        public async Task<List<TitleCard>> TitleChildrenAsync(string id, CancellationToken ct = default(CancellationToken)) =>
            await GetAsync<List<TitleCard>>("/titles/" + Seg(id) + "/children", null, null, null, ct).ConfigureAwait(false) ?? new List<TitleCard>();

        /// <summary>The title page opened: the server prepares the file Play would start (one round trip to a slow source).</summary>
        public Task TitleWarmAsync(string id) => PostUnitAsync("/titles/" + Seg(id) + "/warm");

        public Task TitleSetWatchedAsync(string id, bool watched) =>
            watched ? PostUnitAsync("/titles/" + Seg(id) + "/watched") : DeleteAsync("/titles/" + Seg(id) + "/watched");

        public async Task<TitleMarks> TitleMarksAsync() => await GetAsync<TitleMarks>("/marks").ConfigureAwait(false) ?? new TitleMarks();

        public Task TitleSetWatchlistAsync(string id, bool on) =>
            on ? PutUnitAsync("/titles/" + Seg(id) + "/watchlist") : DeleteAsync("/titles/" + Seg(id) + "/watchlist");

        public Task TitleSetFavoriteAsync(string id, bool on) =>
            on ? PutUnitAsync("/titles/" + Seg(id) + "/favorite") : DeleteAsync("/titles/" + Seg(id) + "/favorite");

        /// <summary>A rating from 1 to 10, or null to clear it.</summary>
        public Task TitleSetRatingAsync(string id, int? rating) =>
            rating != null ? PutUnitAsync("/titles/" + Seg(id) + "/rating", new JObject { ["rating"] = rating.Value }) : DeleteAsync("/titles/" + Seg(id) + "/rating");

        /// <summary>The YouTube key of the title's trailer; throws when there is none.</summary>
        public async Task<string> TitleTrailerKeyAsync(string id) =>
            (await GetAsync<TitleTrailerKey>("/titles/" + Seg(id) + "/trailer").ConfigureAwait(false))?.Key;

        /// <summary>Marks the copies of a movie, episode, season or show as the wrong language and asks for the English version.</summary>
        public Task<TitleWrongLanguageResult> TitleMarkWrongLanguageAsync(string id) =>
            PostAsync<TitleWrongLanguageResult>("/titles/" + Seg(id) + "/wrong-language", new JObject { ["request"] = true });

        // ---- playlists ----

        public async Task<List<TitlePlaylist>> TitlePlaylistsAsync() =>
            await GetAsync<List<TitlePlaylist>>("/playlists").ConfigureAwait(false) ?? new List<TitlePlaylist>();

        public Task TitleAddToPlaylistAsync(string playlistId, IEnumerable<string> titleIds) =>
            PostUnitAsync("/playlists/" + Seg(playlistId) + "/items", new JObject { ["titleIds"] = new JArray(titleIds) });

        public Task<TitlePlaylist> TitleCreatePlaylistAsync(string name, IEnumerable<string> titleIds) =>
            PostAsync<TitlePlaylist>("/playlists", new JObject { ["name"] = name, ["titleIds"] = new JArray(titleIds) });

        // ---- reporting a problem ----

        /// <summary>What people can pick from when reporting a problem; none from an older server.</summary>
        public async Task<List<TitleIssueProblem>> TitleIssueProblemsAsync()
        {
            try { return (await GetAsync<TitleIssueProblemList>("/issues/problems").ConfigureAwait(false))?.Items ?? new List<TitleIssueProblem>(); }
            catch (ApiException e) when (e.Status == 404) { return new List<TitleIssueProblem>(); }
        }

        /// <summary>Reports a problem with a film, show, season or episode; the admins are told.</summary>
        public Task TitleReportIssueAsync(string titleId, string problem, string message = null)
        {
            var o = new JObject { ["titleId"] = titleId, ["problem"] = problem };
            if (!string.IsNullOrWhiteSpace(message)) o["message"] = message.Trim();
            return PostUnitAsync("/issues", o);
        }

        // ---- seasons and episodes the library doesn't have, requests ----

        public async Task<TitleRequestsStatus> TitleRequestsStatusAsync() =>
            await GetAsync<TitleRequestsStatus>("/requests/status").ConfigureAwait(false) ?? new TitleRequestsStatus();

        public Task<TitleMissingReport> TitleMissingAsync(string titleId) => GetAsync<TitleMissingReport>("/titles/" + Seg(titleId) + "/missing");

        /// <summary>A show's seasons with their episodes by TMDB id, shaped like <see cref="TitleMissingAsync"/>.</summary>
        public Task<TitleMissingReport> TmdbShowSeasonsAsync(long tmdbId) =>
            GetAsync<TitleMissingReport>("/requests/shows/" + tmdbId.ToString(System.Globalization.CultureInfo.InvariantCulture) + "/seasons");

        /// <summary>Asks for a film, or for seasons or episodes of a show (mediaType is "movie" or "tv"); all null asks for everything.</summary>
        public Task<TitleCreatedRequest> TitleCreateRequestAsync(string mediaType, long tmdbId, IEnumerable<int> seasons = null, IEnumerable<TitleEpisodeRef> episodes = null)
        {
            var o = new JObject { ["mediaType"] = mediaType, ["tmdbId"] = tmdbId };
            if (seasons != null) o["seasons"] = new JArray(seasons);
            if (episodes != null)
            {
                var arr = new JArray();
                foreach (var e in episodes) arr.Add(new JObject { ["season"] = e.Season, ["episode"] = e.Episode });
                o["episodes"] = arr;
            }
            return PostAsync<TitleCreatedRequest>("/requests", o);
        }

        // ---- a title the library doesn't have ----

        /// <summary>What TMDB knows about a title the library may not have (mediaType is "movie" or "tv").</summary>
        public Task<TmdbTitle> TmdbTitleAsync(string mediaType, long tmdbId, CancellationToken ct = default(CancellationToken)) =>
            GetAsync<TmdbTitle>("/tmdb/" + Seg(mediaType) + "/" + tmdbId.ToString(System.Globalization.CultureInfo.InvariantCulture), null, null, null, ct);

        /// <summary>The open requests for a title (a film, or a show) by TMDB id.</summary>
        public async Task<TitleOpenRequests> TmdbRequestsForAsync(string mediaType, long tmdbId) =>
            await GetAsync<TitleOpenRequests>("/requests/for/" + Seg(mediaType) + "/" + tmdbId.ToString(System.Globalization.CultureInfo.InvariantCulture)).ConfigureAwait(false) ?? new TitleOpenRequests();

        public async Task<List<TitleWantedItem>> TmdbWantedAsync() =>
            (await GetAsync<TitleWantedList>("/wanted").ConfigureAwait(false))?.Items ?? new List<TitleWantedItem>();

        /// <summary>Puts a title on (or takes it off) the profile's list (My List); the server tells them when it arrives.</summary>
        public Task TmdbSetWantedAsync(string mediaType, long tmdbId, string title, int? year, string poster, bool on)
        {
            var path = "/wanted/" + Seg(mediaType) + "/" + tmdbId.ToString(System.Globalization.CultureInfo.InvariantCulture);
            if (!on) return DeleteAsync(path);
            var o = new JObject { ["title"] = title ?? "" };
            if (year != null) o["year"] = year.Value;
            if (!string.IsNullOrEmpty(poster)) o["poster"] = poster;
            return PutUnitAsync(path, o);
        }

        public async Task<string> TmdbTrailerKeyAsync(string mediaType, long tmdbId) =>
            (await GetAsync<TitleTrailerKey>("/charts/trailer/" + Seg(mediaType) + "/" + tmdbId.ToString(System.Globalization.CultureInfo.InvariantCulture)).ConfigureAwait(false))?.Key;
    }
}
