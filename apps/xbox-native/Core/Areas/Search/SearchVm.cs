using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    public enum SearchState { Idle, Loading, Done, Failed }

    /// <summary>
    /// Search and, while nothing is typed, Discover (SearchVm in Android's Vms.kt, films and shows only: the Music,
    /// Audiobooks and E-books chips belong to those areas). Typing waits a moment so each key doesn't search;
    /// a newer search overtakes an older one.
    /// </summary>
    public sealed class SearchVm : Observable
    {
        public const int DebounceMs = 250;

        readonly ApiClient api;
        readonly Func<int, CancellationToken, Task> delay;
        readonly Func<int, int> random;
        CancellationTokenSource searchCts;
        CancellationTokenSource discoverCts;
        string query = "";
        SearchState state = SearchState.Idle;
        string error;
        IReadOnlyList<OutsideHit> outside = new List<OutsideHit>();
        bool outsideEnabled;
        DiscoverPage discover;
        bool discoverLoading;
        string discoverError;
        string genre;
        int pick;

        /// <param name="delay">Waits before searching (tests pass one that returns at once).</param>
        /// <param name="random">Answers a number below its argument (for "Surprise me").</param>
        public SearchVm(ApiClient api, Func<int, CancellationToken, Task> delay = null, Func<int, int> random = null)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            this.delay = delay ?? ((ms, ct) => Task.Delay(ms, ct));
            var rng = new Random();
            this.random = random ?? (n => rng.Next(n));
        }

        public string Query { get => query; private set => Set(ref query, value); }
        public SearchState State { get => state; private set => Set(ref state, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        /// <summary>The library's matches, replaced by each search.</summary>
        public ObservableCollection<TitleCard> Results { get; } = new ObservableCollection<TitleCard>();

        /// <summary>Matches the library doesn't have (TMDB): open one to request it. Only filled where requests are on.</summary>
        public IReadOnlyList<OutsideHit> Outside { get => outside; private set => Set(ref outside, value); }

        /// <summary>Requests are on for this server: look for what the library doesn't have too.</summary>
        public bool OutsideEnabled { get => outsideEnabled; set => Set(ref outsideEnabled, value); }

        /// <summary>The library's matches and the ones it doesn't have in one list, best match first.</summary>
        public IReadOnlyList<SearchEntry> Mixed { get => mixed; private set => Set(ref mixed, value); }
        IReadOnlyList<SearchEntry> mixed = new List<SearchEntry>();

        public bool HasNothing => State == SearchState.Done && Results.Count == 0 && Outside.Count == 0;

        // ---- search ----

        /// <summary>
        /// Searches for what was typed. Blank goes back to Discover. The returned task finishes when this search
        /// has finished or a newer one took over. <paramref name="immediate"/> skips the wait (the Search key).
        /// </summary>
        public async Task SearchAsync(string text, bool immediate = false)
        {
            Query = text ?? "";
            searchCts?.Cancel();
            var cts = searchCts = new CancellationTokenSource();
            var ct = cts.Token;
            var q = Query.Trim();
            if (q.Length == 0)
            {
                Results.Clear();
                Outside = new List<OutsideHit>();
                Mixed = new List<SearchEntry>();
                Error = null;
                State = SearchState.Idle;
                return;
            }
            try
            {
                if (!immediate) await delay(DebounceMs, ct);
                if (ct.IsCancellationRequested) return;
                State = SearchState.Loading;
                Error = null;
                List<TitleCard> found;
                try { found = await api.SearchTitlesAsync(q, ct); }
                catch (Exception e) when (!ct.IsCancellationRequested)
                {
                    Results.Clear();
                    Outside = new List<OutsideHit>();
                    Mixed = new List<SearchEntry>();
                    Error = Friendly.Message(e);
                    State = SearchState.Failed;
                    return;
                }
                if (ct.IsCancellationRequested) return;
                Results.Clear();
                foreach (var c in found) Results.Add(c);
                Outside = new List<OutsideHit>();
                Mixed = SearchMix.Titles(Results, Outside, q);
                State = SearchState.Done;
                // the library's matches are on screen already; what it doesn't have follows
                if (OutsideEnabled)
                {
                    try
                    {
                        var hits = await api.SearchOutsideAsync(q, ct);
                        if (ct.IsCancellationRequested) return;
                        Outside = hits.Where(h => h.TitleId == null).ToList();
                        Mixed = SearchMix.Titles(Results, Outside, q);
                    }
                    catch (Exception)
                    {
                        // not being able to look outside is not a failed search
                    }
                }
            }
            catch (OperationCanceledException)
            {
                // a newer search took over
            }
        }

        // ---- Discover: what Search shows before anything is typed ----

        public DiscoverPage Discover { get => discover; private set => Set(ref discover, value); }
        public bool DiscoverLoading { get => discoverLoading; private set => Set(ref discoverLoading, value); }
        /// <summary>Only set while there is no page to show at all (a later failure keeps the page that is there).</summary>
        public string DiscoverError { get => discoverError; private set => Set(ref discoverError, value); }
        public string Genre { get => genre; private set => Set(ref genre, value); }

        public async Task LoadDiscoverAsync()
        {
            discoverCts?.Cancel();
            var cts = discoverCts = new CancellationTokenSource();
            DiscoverLoading = true;
            try
            {
                var page = await api.DiscoverAsync(pick, Genre, cts.Token);
                if (cts.IsCancellationRequested) return;
                Discover = page;
                DiscoverError = null;
            }
            catch (Exception e) when (!cts.IsCancellationRequested)
            {
                // keep the page on screen while the next one loads; only a first failure shows
                if (Discover == null) DiscoverError = Friendly.Message(e);
            }
            catch (OperationCanceledException)
            {
            }
            finally
            {
                if (!cts.IsCancellationRequested) DiscoverLoading = false;
            }
        }

        /// <summary>A genre chip; null is "For you".</summary>
        public Task ChooseGenreAsync(string id)
        {
            Genre = id;
            pick = 0;
            return LoadDiscoverAsync();
        }

        /// <summary>"Something else": the next pick.</summary>
        public Task NextPickAsync()
        {
            pick += 1;
            return LoadDiscoverAsync();
        }

        /// <summary>"Surprise me": a random genre and pick.</summary>
        public Task SurpriseAsync()
        {
            var genres = Discover?.Genres ?? new List<GenreOption>();
            Genre = genres.Count == 0 ? null : genres[random(genres.Count)].Id;
            pick = random(12);
            return LoadDiscoverAsync();
        }

        /// <summary>"Not interested": tells the server, then shows another pick.</summary>
        public async Task NotInterestedAsync(string titleId)
        {
            try { await api.NotInterestedAsync(titleId); }
            catch (Exception) { /* the next pick comes either way */ }
            await NextPickAsync();
        }

        public Task RecordOpenAsync(string titleId) => api.RecordDiscoverOpenAsync(titleId);
    }
}
