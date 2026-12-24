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
    /// Search and, while nothing is typed, Discover (SearchVm in Android's Vms.kt). The chips pick what it looks through:
    /// Films &amp; shows, Music, Audiobooks or E-books, each mixing what the library has with what can be requested.
    /// Typing waits a moment so each key doesn't search; a newer search overtakes an older one.
    /// </summary>
    public sealed class SearchVm : Observable
    {
        public const int DebounceMs = 250;

        /// <summary>What Search looks through (the chips).</summary>
        public const string Video = "video", Music = "music", Audiobook = "audiobook", Ebook = "ebook";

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
        string kind = Video;
        bool musicEnabled, booksEnabled, musicRequestable, booksRequestable, canRequest = true;
        string busyKey;
        string requestError;
        IReadOnlyList<string> categories = new List<string>();
        IReadOnlyList<CategoryRef> pills = new List<CategoryRef>();

        /// <param name="delay">Waits before searching (tests pass one that returns at once).</param>
        /// <param name="random">Answers a number below its argument (for "Surprise me").</param>
        public SearchVm(ApiClient api, Func<int, CancellationToken, Task> delay = null, Func<int, int> random = null)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            this.delay = delay ?? ((ms, ct) => Task.Delay(ms, ct));
            var rng = new Random();
            this.random = random ?? (n => rng.Next(n));
        }

        /// <summary>Category pills under the chips: only titles in all of them (the library's, not TMDB's).</summary>
        public IReadOnlyList<string> Categories { get => categories; private set => Set(ref categories, value); }
        public IReadOnlyList<CategoryRef> Pills { get => pills; private set => Set(ref pills, value); }

        readonly Dictionary<string, string> names = new Dictionary<string, string>();

        /// <summary>What a picked category is called: the first-level ones from the pills, deeper ones ("Thrillers > Heist") as the server names them.</summary>
        public string NameOf(string id)
            => names.TryGetValue(id, out var n) ? n : Pills.FirstOrDefault(p => p.Id == id)?.Name ?? id;

        /// <summary>Asks the server for the names of picked categories it hasn't been asked about yet.</summary>
        public async Task ResolveNamesAsync()
        {
            var changed = false;
            foreach (var id in Categories.ToList())
            {
                if (names.ContainsKey(id)) continue;
                try { names[id] = await api.CategoryNameAsync(id).ConfigureAwait(false); changed = true; }
                catch (Exception) { /* shown as its id */ }
            }
            if (changed) NamesChanged?.Invoke();
        }

        /// <summary>Raised when a picked category's name arrived.</summary>
        public event Action NamesChanged;

        /// <summary>Reads the pills this profile gets (call when the page opens; hidden categories are left out by the server).</summary>
        public async Task LoadPillsAsync()
        {
            try { Pills = CategoryPills.Pills(await api.CategoriesAsync("all").ConfigureAwait(false)); }
            catch (Exception) { /* no pills */ }
        }

        public Task ToggleCategoryAsync(string id)
        {
            Categories = CategoryPills.Toggled(Categories, id);
            return SearchAsync(Query, true);
        }

        public Task ClearCategoriesAsync()
        {
            if (Categories.Count == 0) return Task.CompletedTask;
            Categories = new List<string>();
            return SearchAsync(Query, true);
        }

        public string Query { get => query; private set => Set(ref query, value); }
        public SearchState State { get => state; private set => Set(ref state, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        /// <summary>The library's matches, replaced by each search.</summary>
        public ObservableCollection<TitleCard> Results { get; } = new ObservableCollection<TitleCard>();

        /// <summary>Matches in a category this profile hid: not results, listed folded at the very bottom ("Hidden by you").</summary>
        public ObservableCollection<TitleCard> Hidden { get; } = new ObservableCollection<TitleCard>();

        /// <summary>Matches the library doesn't have (TMDB): open one to request it. Only filled where requests are on.</summary>
        public IReadOnlyList<OutsideHit> Outside { get => outside; private set => Set(ref outside, value); }

        /// <summary>Requests are on for this server: look for what the library doesn't have too.</summary>
        public bool OutsideEnabled { get => outsideEnabled; set => Set(ref outsideEnabled, value); }

        /// <summary>The library's matches and the ones it doesn't have in one list, best match first.</summary>
        public IReadOnlyList<SearchEntry> Mixed { get => mixed; private set => Set(ref mixed, value); }
        IReadOnlyList<SearchEntry> mixed = new List<SearchEntry>();

        public bool HasNothing => State == SearchState.Done && (Kind == Video ? Results.Count == 0 && Outside.Count == 0 && Hidden.Count == 0 : Mixed.Count == 0);

        // ---- what it looks through ----

        public string Kind { get => kind; private set => Set(ref kind, value); }

        /// <summary>The server has a music library / a books library: the Music, Audiobooks and E-books chips show.</summary>
        public bool MusicEnabled { get => musicEnabled; set => Set(ref musicEnabled, value); }
        public bool BooksEnabled { get => booksEnabled; set => Set(ref booksEnabled, value); }

        /// <summary>Music or books can be asked for as well (Tachyon's own requests are set up).</summary>
        public bool MusicRequestable { get => musicRequestable; private set => Set(ref musicRequestable, value); }
        public bool BooksRequestable { get => booksRequestable; private set => Set(ref booksRequestable, value); }

        /// <summary>This profile may ask for things; without it the chips show no Request.</summary>
        public bool CanRequest { get => canRequest; private set => Set(ref canRequest, value); }

        /// <summary>The chips: (kind, label), only the kinds the server has.</summary>
        public IReadOnlyList<KeyValuePair<string, string>> Kinds
        {
            get
            {
                var l = new List<KeyValuePair<string, string>> { new KeyValuePair<string, string>(Video, "Films & shows") };
                if (MusicEnabled) l.Add(new KeyValuePair<string, string>(Music, "Music"));
                if (BooksEnabled)
                {
                    l.Add(new KeyValuePair<string, string>(Audiobook, "Audiobooks"));
                    l.Add(new KeyValuePair<string, string>(Ebook, "E-books"));
                }
                return l;
            }
        }

        /// <summary>The kind in force: the chosen one, if the server has it.</summary>
        public string ShownKind => Kinds.Any(k => k.Key == Kind) ? Kind : Video;

        /// <summary>A chip: search again, in that kind, at once.</summary>
        public Task ChooseKindAsync(string k)
        {
            if (k == Kind) return Task.CompletedTask;
            Kind = k;
            return SearchAsync(Query, true);
        }

        /// <summary>What may be requested here (the requests status; call it when the page opens).</summary>
        public async Task LoadRequestStatusAsync()
        {
            try
            {
                var s = await api.TitleRequestsStatusAsync().ConfigureAwait(false);
                MusicRequestable = s.Music;
                BooksRequestable = s.Books;
                CanRequest = s.CanRequest;
            }
            catch (Exception)
            {
                // not knowing is not a reason to hide the chips: asking will say if it isn't allowed
            }
        }

        // ---- the chips ----

        /// <summary>The key of the request on its way (its chip says "Requesting…"), or null.</summary>
        public string BusyKey { get => busyKey; private set => Set(ref busyKey, value); }

        /// <summary>Why the last request did not go through, in plain words; null when fine.</summary>
        public string RequestError { get => requestError; private set => Set(ref requestError, value); }

        /// <summary>The label for the card's chip, or null when there is none (Request for a profile that can't ask).</summary>
        public string PillOf(SearchEntry e)
        {
            var p = e.Pill;
            return p == "request" && !CanRequest ? null : p;
        }

        /// <summary>Asks for a film, album or book in place. False when it can't be done here (a show or artist: open its page) or failed (<see cref="RequestError"/>).</summary>
        public async Task<bool> RequestAsync(SearchEntry e)
        {
            if (e.InLibrary || e.Pill == "requested" || BusyKey != null) return false;
            var action = SearchChips.ActionFor(e, CanRequest);
            if (action != ChipAction.RequestNow) return false;
            BusyKey = e.Key;
            RequestError = null;
            try
            {
                if (e.Outside != null) await api.TitleCreateRequestAsync(e.Outside.MediaType, e.Outside.TmdbId).ConfigureAwait(false);
                else if (e.AskAlbum != null) await api.RqRequestMusicAsync("album", e.AskAlbum.Mbid).ConfigureAwait(false);
                else await api.RqRequestBookAsync(e.BookKind, e.AskBook.Work).ConfigureAwait(false);
                e.AskedHere = true;
                return true;
            }
            catch (Exception ex)
            {
                RequestError = Friendly.Message(ex);
                return false;
            }
            finally
            {
                BusyKey = null;
            }
        }

        /// <summary>
        /// The id the Play chip on a film or show starts: the film itself, or a show's next (or resumed) episode. Null when a show's
        /// next episode could not be found out: open its page instead.
        /// </summary>
        public async Task<string> PlayTargetAsync(TitleCard card)
        {
            if (card.Kind != "show") return card.Id;
            try
            {
                var d = await api.TitleDetailAsync(card.Id).ConfigureAwait(false);
                return SearchChips.PlayTargetId(true, card.Id, d?.Next?.Id);
            }
            catch (Exception)
            {
                return null;
            }
        }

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
                Hidden.Clear();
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
                if (ShownKind != Video)
                {
                    Results.Clear();
                    Hidden.Clear();
                    Outside = new List<OutsideHit>();
                    await SearchKindAsync(ShownKind, q, ct).ConfigureAwait(false);
                    return;
                }
                SearchResult found;
                try { found = await api.SearchAllAsync(q, ct, Categories); }
                catch (Exception e) when (!ct.IsCancellationRequested)
                {
                    Results.Clear();
                    Hidden.Clear();
                    Outside = new List<OutsideHit>();
                    Mixed = new List<SearchEntry>();
                    Error = Friendly.Message(e);
                    State = SearchState.Failed;
                    return;
                }
                if (ct.IsCancellationRequested) return;
                Results.Clear();
                foreach (var c in found.Items) Results.Add(c);
                Hidden.Clear();
                foreach (var c in found.Hidden) Hidden.Add(c);
                Outside = new List<OutsideHit>();
                Mixed = SearchMix.Titles(Results, Outside, q);
                State = SearchState.Done;
                // the library's matches are on screen already; what it doesn't have follows
                // titles outside the library have no categories, so a narrowed search leaves them out
                if (OutsideEnabled && Categories.Count == 0)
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

        /// <summary>Music, Audiobooks or E-books: the library's matches beside what can be requested, in one list, best match first.</summary>
        async Task SearchKindAsync(string k, string q, CancellationToken ct)
        {
            List<SearchEntry> mix;
            try
            {
                if (k == Music)
                {
                    var ask = MusicRequestable ? AskQuietly(() => api.RqMusicSearchAsync(q, ct)) : Task.FromResult<RqMusicSearch>(null);
                    var lib = await api.SearchLibraryMusicAsync(q, ct).ConfigureAwait(false);
                    var rq = await ask.ConfigureAwait(false);
                    mix = SearchMix.Artists(lib.Artists, rq?.Artists, q).Concat(SearchMix.Albums(lib.Albums, rq?.Albums, q)).ToList();
                }
                else
                {
                    var ask = BooksRequestable ? AskQuietly(() => api.RqBookSearchAsync(q, k, ct)) : Task.FromResult<RqBookSearch>(null);
                    var page = await api.BooksAsync(null, k, null, 100, q, ct).ConfigureAwait(false);
                    var rq = await ask.ConfigureAwait(false);
                    mix = SearchMix.Books(page.Items, rq?.Books, k, q);
                }
            }
            catch (Exception e) when (!ct.IsCancellationRequested)
            {
                Mixed = new List<SearchEntry>();
                Error = Friendly.Message(e);
                State = SearchState.Failed;
                return;
            }
            if (ct.IsCancellationRequested) return;
            Mixed = mix;
            State = SearchState.Done;
        }

        /// <summary>What can be requested is a bonus: not being able to look is not a failed search.</summary>
        static async Task<T> AskQuietly<T>(Func<Task<T>> ask) where T : class
        {
            try { return await ask().ConfigureAwait(false); }
            catch (Exception) { return null; }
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
