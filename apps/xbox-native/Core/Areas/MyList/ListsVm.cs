using Tachyon.Core.Playback;
using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// A grid of titles that loads a page at a time, to the end (PagedListVm in Android): My List and one collection.
    /// The screen calls <see cref="StartAsync"/> once and <see cref="LoadMoreAsync"/> when the last rows come into view.
    /// </summary>
    public sealed class TitleListVm : Observable
    {
        public const int PrefetchAhead = 12;

        readonly CursorPager<TitleCard> pager;
        bool loading;
        bool done;
        string error;

        public TitleListVm(Func<string, Task<Page<TitleCard>>> fetch) => pager = new CursorPager<TitleCard>(fetch);

        public ObservableCollection<TitleCard> Items { get; } = new ObservableCollection<TitleCard>();
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public bool Done { get => done; private set => Set(ref done, value); }
        /// <summary>A plain sentence when the last load failed; null otherwise.</summary>
        public string Error { get => error; private set => Set(ref error, value); }
        public bool IsEmpty => Items.Count == 0 && !Loading && Error == null;

        public Task StartAsync() => LoadMoreAsync();

        public bool NeedsMore(int index) => !Done && !Loading && Items.Count > 0 && index >= Items.Count - PrefetchAhead;

        /// <summary>Loads the next page (also the "Try again" after an error).</summary>
        public async Task LoadMoreAsync()
        {
            if (pager.Loading || pager.Done) return;
            Loading = true;
            Error = null;
            try
            {
                var added = await pager.LoadMoreAsync();
                if (added == null) return;
                foreach (var c in added) Items.Add(c);
                Done = pager.Done;
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { if (!pager.Loading) Loading = false; }
        }
    }

    /// <summary>My List: the saved titles, what is waiting for the library to get it, and what the profile loved.</summary>
    public sealed class MyListVm
    {
        readonly ApiClient api;

        public MyListVm(ApiClient api)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            Saved = new TitleListVm(c => api.WatchlistAsync(c));
        }

        public TitleListVm Saved { get; }
        /// <summary>Put on My List before the library had them.</summary>
        public List<TitleWantedItem> Waiting { get; private set; } = new List<TitleWantedItem>();
        public List<TitleCard> Loved { get; private set; } = new List<TitleCard>();

        /// <summary>Loads all three. The extras are a nicety: when they fail the list below still shows.</summary>
        public async Task StartAsync()
        {
            var extras = Task.WhenAll(LoadWaiting(), LoadLoved());
            await Saved.StartAsync();
            await extras;
        }

        async Task LoadWaiting()
        {
            try { Waiting = await api.TmdbWantedAsync(); }
            catch (Exception) { Waiting = new List<TitleWantedItem>(); }
        }

        async Task LoadLoved()
        {
            try { Loved = await api.FavoritesAsync(); }
            catch (Exception) { Loved = new List<TitleCard>(); }
        }
    }

    /// <summary>One collection: its name, description and titles.</summary>
    public sealed class CollectionVm : Observable
    {
        readonly ApiClient api;
        CollectionSummary info;

        public CollectionVm(ApiClient api, string id)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            CollectionId = id;
            Titles = new TitleListVm(c => api.CollectionTitlesAsync(id, c));
        }

        public string CollectionId { get; }
        public TitleListVm Titles { get; }
        public CollectionSummary Info { get => info; private set => Set(ref info, value); }

        public async Task StartAsync()
        {
            var infoTask = LoadInfo();
            await Titles.StartAsync();
            await infoTask;
        }

        async Task LoadInfo()
        {
            try { Info = await api.CollectionInfoAsync(CollectionId); }
            catch (Exception) { /* the name is a nicety; the titles show the real error */ }
        }

        /// <summary>The queue "Play all" and "Shuffle" start.</summary>
        public QueueRequest Queue(bool shuffle) => new QueueRequest { CollectionId = CollectionId, Shuffle = shuffle ? (bool?)true : null };
    }

    /// <summary>Collections: the streaming charts on top, then the collections, searchable and sortable.</summary>
    public sealed class CollectionsVm : Observable
    {
        readonly ApiClient api;
        List<CollectionSummary> collections;
        List<Chart> charts = new List<Chart>();
        string query = "";
        bool byName;
        bool loading = true;
        string error;
        int version;

        public CollectionsVm(ApiClient api) => this.api = api ?? throw new ArgumentNullException(nameof(api));

        /// <summary>Null until the first answer.</summary>
        public List<CollectionSummary> Collections { get => collections; private set => Set(ref collections, value); }
        public List<Chart> Charts { get => charts; private set => Set(ref charts, value); }
        public string Query { get => query; private set => Set(ref query, value); }
        public bool ByName { get => byName; private set => Set(ref byName, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        public async Task StartAsync()
        {
            var chartsTask = LoadCharts();
            await RefreshAsync();
            await chartsTask;
        }

        async Task LoadCharts()
        {
            try { Charts = NewHotLogic.Filled(await api.ChartsPageAsync()); }
            catch (Exception) { Charts = new List<Chart>(); }
        }

        public async Task RefreshAsync()
        {
            var mine = ++version;
            var q = Query; var n = ByName;
            Loading = true;
            try
            {
                var list = await api.CollectionsListAsync(string.IsNullOrWhiteSpace(q) ? null : q, n);
                if (mine != version) return;
                Collections = list;
                Error = null;
            }
            catch (Exception e)
            {
                if (mine != version) return;
                Error = Friendly.Message(e);
            }
            finally { if (mine == version) Loading = false; }
        }

        public Task SearchAsync(string text)
        {
            var q = (text ?? "").Trim();
            if (q == Query) return Task.CompletedTask;
            Query = q;
            return RefreshAsync();
        }

        public Task SortByNameAsync(bool on)
        {
            if (on == ByName) return Task.CompletedTask;
            ByName = on;
            return RefreshAsync();
        }

        /// <summary>The charts only show before anything is searched for.</summary>
        public IEnumerable<Chart> ChartsShown => string.IsNullOrWhiteSpace(Query) ? Charts : Enumerable.Empty<Chart>();
    }

    /// <summary>Playlists: the list, and making a new one.</summary>
    public sealed class PlaylistsVm : Observable
    {
        readonly ApiClient api;
        List<VideoPlaylistSummary> playlists;
        bool loading = true;
        string error;

        public PlaylistsVm(ApiClient api) => this.api = api ?? throw new ArgumentNullException(nameof(api));

        public List<VideoPlaylistSummary> Playlists { get => playlists; private set => Set(ref playlists, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        public async Task StartAsync()
        {
            Loading = true;
            try
            {
                Playlists = await api.VideoPlaylistsAsync();
                Error = null;
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Loading = false; }
        }

        /// <summary>Makes a playlist and reloads. The new playlist's id, or null (with <see cref="Error"/> set) when it failed.</summary>
        public async Task<string> CreateAsync(string name)
        {
            name = (name ?? "").Trim();
            if (name.Length == 0) return null;
            try
            {
                var made = await api.CreateVideoPlaylistAsync(name);
                await StartAsync();
                return made?.Id;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
                return null;
            }
        }
    }

    /// <summary>One playlist: its entries, taking one out, deleting it.</summary>
    public sealed class PlaylistVm : Observable
    {
        readonly ApiClient api;
        VideoPlaylistDetail detail;
        bool loading = true;
        string error;

        public PlaylistVm(ApiClient api, string id)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            PlaylistId = id;
        }

        public string PlaylistId { get; }
        public VideoPlaylistDetail Detail { get => detail; private set => Set(ref detail, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        public async Task StartAsync()
        {
            Loading = true;
            try
            {
                Detail = await api.VideoPlaylistAsync(PlaylistId);
                Error = null;
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Loading = false; }
        }

        public async Task RemoveAsync(string itemId)
        {
            try { await api.RemoveFromVideoPlaylistAsync(PlaylistId, itemId); }
            catch (Exception e) { Error = Friendly.Message(e); return; }
            await StartAsync();
        }

        /// <summary>True when the playlist is gone.</summary>
        public async Task<bool> DeleteAsync()
        {
            try { await api.DeleteVideoPlaylistAsync(PlaylistId); return true; }
            catch (Exception e) { Error = Friendly.Message(e); return false; }
        }

        /// <summary>"Play all", "Shuffle", or one entry (Play from there).</summary>
        public QueueRequest Queue(bool shuffle, string startItemId = null) => new QueueRequest
        {
            PlaylistId = PlaylistId,
            Shuffle = shuffle ? (bool?)true : null,
            StartItemId = startItemId,
        };
    }
}
