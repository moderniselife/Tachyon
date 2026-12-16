using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// The buttons under a title (Android's TitleActionsVm): My List (watchlist), the heart, "Not for me", playlists,
    /// reporting a problem, "Wrong language", the trailer. Changes show at once and are undone when the server says no.
    /// </summary>
    public sealed class TitleActionsVm : Observable
    {
        readonly ApiClient api;
        readonly string id;
        bool? inWatchlist, favorite, disliked;
        string message;
        List<TitlePlaylist> playlists = new List<TitlePlaylist>();
        List<TitleIssueProblem> problems = new List<TitleIssueProblem>();

        public TitleActionsVm(ApiClient api, string id)
        {
            this.api = api;
            this.id = id;
        }

        public bool? InWatchlist { get => inWatchlist; private set => Set(ref inWatchlist, value); }
        public bool? Favorite { get => favorite; private set => Set(ref favorite, value); }
        /// <summary>"Not for me": rated one star, so recommendations leave it and titles like it out.</summary>
        public bool? Disliked { get => disliked; private set => Set(ref disliked, value); }
        public string Message { get => message; set => Set(ref message, value); }
        public List<TitlePlaylist> Playlists { get => playlists; private set => Set(ref playlists, value); }
        /// <summary>What "Report a problem" offers (empty until loaded).</summary>
        public List<TitleIssueProblem> Problems { get => problems; private set => Set(ref problems, value); }

        /// <summary>Asks the server to get the file ready while the page is read, so Play starts at once.</summary>
        public async Task WarmAsync()
        {
            try { await api.TitleWarmAsync(id); }
            catch (Exception) { /* only a head start */ }
        }

        public void Sync(TitleDetail d)
        {
            InWatchlist = d.InWatchlist;
            Favorite = d.Favorite;
            Disliked = (d.UserRating ?? int.MaxValue) <= TitleLogic.DislikeRating;
        }

        public async Task ToggleWatchlistAsync()
        {
            var on = !(InWatchlist ?? false);
            InWatchlist = on;
            try { await api.TitleSetWatchlistAsync(id, on); }
            catch (Exception) { InWatchlist = !on; }
        }

        public async Task ToggleFavoriteAsync()
        {
            var on = !(Favorite ?? false);
            Favorite = on;
            var undoDislike = on && Disliked == true;
            if (undoDislike) Disliked = false;
            try
            {
                await api.TitleSetFavoriteAsync(id, on);
                if (undoDislike) await api.TitleSetRatingAsync(id, null);
            }
            catch (Exception)
            {
                Favorite = !on;
                if (undoDislike) Disliked = true;
            }
        }

        public async Task ToggleDislikeAsync()
        {
            var on = !(Disliked ?? false);
            Disliked = on;
            var wasLoved = on && Favorite == true;
            if (wasLoved) Favorite = false;
            try
            {
                await api.TitleSetRatingAsync(id, on ? TitleLogic.DislikeRating : (int?)null);
                if (wasLoved) await api.TitleSetFavoriteAsync(id, false);
            }
            catch (Exception)
            {
                Disliked = !on;
                if (wasLoved) Favorite = true;
            }
        }

        public async Task LoadProblemsAsync()
        {
            if (Problems.Count > 0) return;
            try { Problems = await api.TitleIssueProblemsAsync(); }
            catch (Exception) { Problems = new List<TitleIssueProblem>(); }
        }

        public async Task ReportAsync(string targetId, TitleIssueProblem problem, string note)
        {
            try
            {
                await api.TitleReportIssueAsync(targetId, problem.Key, note);
                Message = "Thanks. Your report (" + problem.Label.ToLowerInvariant() + ") was sent.";
            }
            catch (Exception e) { Message = Friendly.Message(e); }
        }

        public async Task MarkWrongLanguageAsync(string targetId, string label)
        {
            try { Message = (await api.TitleMarkWrongLanguageAsync(targetId)).Summary(label); }
            catch (Exception e) { Message = Friendly.Message(e); }
        }

        /// <summary>The YouTube key of the trailer, or null (with a message) when there is none.</summary>
        public async Task<string> TrailerKeyAsync()
        {
            try
            {
                var key = await api.TitleTrailerKeyAsync(id);
                if (!string.IsNullOrEmpty(key)) return key;
            }
            catch (Exception) { }
            Message = "There's no trailer for this one.";
            return null;
        }

        public async Task LoadPlaylistsAsync()
        {
            try { Playlists = await api.TitlePlaylistsAsync(); }
            catch (Exception) { Playlists = new List<TitlePlaylist>(); }
        }

        public async Task AddToPlaylistAsync(string playlistId)
        {
            try { await api.TitleAddToPlaylistAsync(playlistId, new[] { id }); Message = "Added to playlist"; }
            catch (Exception e) { Message = Friendly.Message(e); }
        }

        public async Task CreatePlaylistAsync(string name)
        {
            if (string.IsNullOrWhiteSpace(name)) return;
            var clean = name.Trim();
            try { await api.TitleCreatePlaylistAsync(clean, new[] { id }); Message = "Created \"" + clean + "\""; }
            catch (Exception e) { Message = Friendly.Message(e); }
        }
    }
}
