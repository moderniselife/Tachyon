using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// A title page's logic (Android's TitleVm): the title, the chosen season and its episodes, this profile's hearts
    /// and ratings on episodes, and the seasons and episodes the library doesn't have (with Request). It never
    /// touches the screen: the page listens to PropertyChanged ("Detail", "Episodes", "Marks", "Missing", "Busy").
    /// </summary>
    public sealed class TitleVm : Observable
    {
        readonly ApiClient api;
        int seasonToken;

        TitleDetail detail;
        string detailError;
        bool detailLoading = true;
        TitleCard selectedSeason;
        List<TitleCard> episodes = new List<TitleCard>();
        bool episodesLoading = true;
        string episodesError;
        TitleMissingReport missing;
        int? requesting;
        TitleEpisodeRef requestingEpisode;
        string requestError;
        bool watchedBusy;
        bool? watchedOverride;
        string notice;
        int noticeVersion;
        int marksVersion, requestsVersion;

        public TitleVm(ApiClient api, string id)
        {
            this.api = api;
            Id = id;
        }

        public string Id { get; }

        public TitleDetail Detail { get => detail; private set => Set(ref detail, value); }
        public bool DetailLoading { get => detailLoading; private set => Set(ref detailLoading, value); }
        /// <summary>Plain words when the page couldn't load; null otherwise.</summary>
        public string DetailError { get => detailError; private set => Set(ref detailError, value); }

        public TitleCard SelectedSeason { get => selectedSeason; private set => Set(ref selectedSeason, value); }
        public List<TitleCard> Episodes { get => episodes; private set => Set(ref episodes, value); }
        public bool EpisodesLoading { get => episodesLoading; private set => Set(ref episodesLoading, value); }
        public string EpisodesError { get => episodesError; private set => Set(ref episodesError, value); }

        /// <summary>This profile's hearts on episodes (ids).</summary>
        public HashSet<string> Loved { get; } = new HashSet<string>();
        /// <summary>This profile's 1-10 ratings.</summary>
        public Dictionary<string, int> Ratings { get; } = new Dictionary<string, int>();
        /// <summary>Changes whenever Loved or Ratings did ("Marks").</summary>
        public int MarksVersion { get => marksVersion; private set => Set(ref marksVersion, value, "Marks"); }

        /// <summary>Seasons and episodes the library doesn't have, when requests are available to this profile.</summary>
        public TitleMissingReport Missing { get => missing; private set => Set(ref missing, value); }
        public int? Requesting { get => requesting; private set => Set(ref requesting, value); }
        public TitleEpisodeRef RequestingEpisode { get => requestingEpisode; private set => Set(ref requestingEpisode, value); }
        public List<int> Requested { get; } = new List<int>();
        public List<TitleEpisodeRef> RequestedEpisodes { get; } = new List<TitleEpisodeRef>();
        public string RequestError { get => requestError; private set => Set(ref requestError, value); }
        /// <summary>Changes whenever a request went in ("Requests").</summary>
        public int RequestsVersion { get => requestsVersion; private set => Set(ref requestsVersion, value, "Requests"); }

        public bool WatchedBusy { get => watchedBusy; private set => Set(ref watchedBusy, value); }
        /// <summary>What the page's own Watched button shows until the page is read again: it flips at once.</summary>
        public bool? WatchedOverride { get => watchedOverride; private set => Set(ref watchedOverride, value); }
        /// <summary>A short line above the buttons ("Marked as watched"); it clears itself after a few seconds.</summary>
        public string Notice { get => notice; private set => Set(ref notice, value); }

        async Task SayAsync(string text)
        {
            var mine = ++noticeVersion;
            Notice = text;
            await Task.Delay(NoticeMs);
            if (mine == noticeVersion) Notice = null;
        }

        /// <summary>How long the line stays (tests make it short).</summary>
        public int NoticeMs { get; set; } = 4000;

        // ---- loading ----

        public Task LoadAsync() => RefreshAsync();

        public async Task RefreshAsync()
        {
            var marks = LoadMarksAsync();
            if (Detail == null) { DetailLoading = true; DetailError = null; }
            TitleDetail d;
            try { d = await api.TitleDetailAsync(Id); }
            catch (Exception e)
            {
                // a failed refresh keeps the page that is on screen
                if (Detail == null) DetailError = Friendly.Message(e);
                DetailLoading = false;
                await marks;
                return;
            }
            DetailError = null;
            Detail = d;
            DetailLoading = false;

            if (d.Kind == "show" || d.Seasons.Count > 0)
            {
                if (d.Kind == "show") _ = LoadMissingAsync();
                var pick = TitleLogic.PickSeason(d, SelectedSeason);
                if (pick != null) await SelectSeasonAsync(pick);
                else { SelectedSeason = null; Episodes = new List<TitleCard>(); EpisodesLoading = false; EpisodesError = null; }
            }
            else if (d.Kind == "season")
            {
                await LoadEpisodesAsync(Id, ++seasonToken);
            }
            else
            {
                Episodes = new List<TitleCard>();
                EpisodesLoading = false;
                EpisodesError = null;
            }
            await marks;
        }

        public async Task SelectSeasonAsync(TitleCard season)
        {
            SelectedSeason = season;
            EpisodesLoading = true;
            EpisodesError = null;
            Episodes = new List<TitleCard>();
            await LoadEpisodesAsync(season.Id, ++seasonToken);
        }

        async Task LoadEpisodesAsync(string id, int token)
        {
            try
            {
                var list = await api.TitleChildrenAsync(id);
                if (token != seasonToken) return; // another season was picked meanwhile
                Episodes = list;
                EpisodesError = null;
            }
            catch (Exception e)
            {
                if (token != seasonToken) return;
                EpisodesError = Friendly.Message(e);
            }
            if (token == seasonToken) EpisodesLoading = false;
        }

        async Task LoadMarksAsync()
        {
            try
            {
                var m = await api.TitleMarksAsync();
                Loved.Clear(); foreach (var f in m.Favorites) Loved.Add(f);
                Ratings.Clear(); foreach (var kv in m.Ratings) Ratings[kv.Key] = kv.Value;
                MarksVersion++;
            }
            catch (Exception)
            {
                // hearts and stars are a nicety: the page works without them
            }
        }

        async Task LoadMissingAsync()
        {
            try
            {
                var status = await api.TitleRequestsStatusAsync();
                if (status.Enabled && status.CanRequest) Missing = await api.TitleMissingAsync(Id);
            }
            catch (Exception)
            {
                // no "Not in your library" section when it can't be worked out
            }
        }

        // ---- what the library doesn't have ----

        public bool IsSeasonRequested(int number) => (Missing?.IsRequested(number) ?? false) || Requested.Contains(number);

        public bool IsEpisodeRequested(int season, int episode) =>
            (Missing?.IsEpisodeRequested(season, episode) ?? false) || RequestedEpisodes.Contains(new TitleEpisodeRef(season, episode));

        /// <summary>The aired episodes of one season the library doesn't have.</summary>
        public List<TitleMissingEpisode> GapsFor(int? seasonNumber)
        {
            if (seasonNumber == null || Missing == null) return new List<TitleMissingEpisode>();
            var s = Missing.Seasons.FirstOrDefault(x => x.Number == seasonNumber.Value && !x.WholeSeasonMissing);
            return s?.Missing ?? new List<TitleMissingEpisode>();
        }

        /// <summary>Whole seasons the library has none of (aired), not counting ones it has.</summary>
        public List<TitleMissingSeason> AbsentSeasons()
        {
            if (Missing == null || Detail == null) return new List<TitleMissingSeason>();
            var have = new HashSet<int>(Detail.Seasons.Where(s => s.Number != null).Select(s => s.Number.Value));
            return Missing.Seasons.Where(s => s.WholeSeasonMissing && !have.Contains(s.Number)).ToList();
        }

        /// <summary>Seasons not out yet (the next one of a show still running, too).</summary>
        public List<TitleUpcomingSeason> ComingSeasons()
        {
            if (Missing == null || Detail == null) return new List<TitleUpcomingSeason>();
            var have = new HashSet<int>(Detail.Seasons.Where(s => s.Number != null).Select(s => s.Number.Value));
            return Missing.UpcomingSeasons.Where(s => !have.Contains(s.Number)).ToList();
        }

        public async Task RequestSeasonAsync(int number)
        {
            var tmdb = Missing?.TmdbId ?? 0;
            if (tmdb == 0 || Requesting != null) return;
            Requesting = number;
            RequestError = null;
            try { await api.TitleCreateRequestAsync("tv", tmdb, new[] { number }); Requested.Add(number); RequestsVersion++; }
            catch (Exception e) { RequestError = Friendly.Message(e); }
            Requesting = null;
        }

        public async Task RequestEpisodeAsync(int season, int episode)
        {
            var tmdb = Missing?.TmdbId ?? 0;
            if (tmdb == 0 || RequestingEpisode != null) return;
            var refEp = new TitleEpisodeRef(season, episode);
            RequestingEpisode = refEp;
            RequestError = null;
            try { await api.TitleCreateRequestAsync("tv", tmdb, null, new[] { refEp }); RequestedEpisodes.Add(refEp); RequestsVersion++; }
            catch (Exception e) { RequestError = Friendly.Message(e); }
            RequestingEpisode = null;
        }

        // ---- marks ----

        /// <summary>The heart on an episode.</summary>
        public async Task ToggleLoveAsync(string target)
        {
            var on = !Loved.Contains(target);
            if (on) Loved.Add(target); else Loved.Remove(target);
            MarksVersion++;
            try { await api.TitleSetFavoriteAsync(target, on); }
            catch (Exception)
            {
                if (on) Loved.Remove(target); else Loved.Add(target);
                MarksVersion++;
            }
        }

        /// <summary>1 to 5 stars (stored as 1-10), or null to clear.</summary>
        public async Task RateAsync(string target, int? stars)
        {
            Ratings.TryGetValue(target, out var before);
            var had = Ratings.ContainsKey(target);
            if (stars == null) Ratings.Remove(target); else Ratings[target] = TitleLogic.RatingOfStars(stars.Value);
            MarksVersion++;
            try { await api.TitleSetRatingAsync(target, stars == null ? (int?)null : TitleLogic.RatingOfStars(stars.Value)); }
            catch (Exception)
            {
                if (had) Ratings[target] = before; else Ratings.Remove(target);
                MarksVersion++;
            }
        }

        public async Task ToggleWatchedAsync(string target, bool watched)
        {
            // Show it first, then ask the server; put it back if the server says no.
            var before = Episodes.Select(e => e.Watched).ToList();
            var wasOverride = WatchedOverride;
            var all = target == Id;
            if (all) WatchedOverride = watched;
            var shown = Episodes.ToList();
            foreach (var e in shown) if (all || e.Id == target) e.Watched = watched;
            Episodes = shown;
            var announced = SayAsync(watched ? "Marked as watched" : "Marked as unwatched");
            WatchedBusy = true;
            var failed = false;
            try { await api.TitleSetWatchedAsync(target, watched); }
            catch (Exception ex)
            {
                failed = true;
                if (all) WatchedOverride = wasOverride;
                var back = Episodes.ToList();
                for (var i = 0; i < back.Count && i < before.Count; i++) back[i].Watched = before[i];
                Episodes = back;
                var ignored = SayAsync(Friendly.Message(ex));
            }
            WatchedBusy = false;
            if (!failed) { await RefreshAsync(); WatchedOverride = null; }
        }
    }
}
