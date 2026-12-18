using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>A grid that loads a page at a time to the end (PagedListVm in Android): the albums and the artists.</summary>
    public sealed class MusicPagedVm<T> : Observable
    {
        public const int PrefetchAhead = 12;

        readonly CursorPager<T> pager;
        bool loading;
        bool done;
        string error;

        public MusicPagedVm(Func<string, Task<Page<T>>> fetch) => pager = new CursorPager<T>(fetch);

        public ObservableCollection<T> Items { get; } = new ObservableCollection<T>();
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public bool Done { get => done; private set => Set(ref done, value); }
        /// <summary>A plain sentence when the last load failed; null otherwise.</summary>
        public string Error { get => error; private set => Set(ref error, value); }
        public bool IsEmpty => Items.Count == 0 && !Loading && Error == null && Done;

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

    /// <summary>One music library: its albums, artists and the "For you" rows (MusicScreen's three tabs in Android's MusicScreens.kt).</summary>
    public sealed class MusicLibraryVm : Observable
    {
        readonly ApiClient api;
        List<PickRow<AlbumCard>> picks;
        string picksError;
        bool picksLoading;

        public MusicLibraryVm(ApiClient api, string libraryId)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            LibraryId = libraryId;
            Albums = new MusicPagedVm<AlbumCard>(c => api.AlbumsAsync(libraryId, "title", c));
            Artists = new MusicPagedVm<ArtistCard>(c => api.ArtistsAsync(libraryId, c));
        }

        public string LibraryId { get; }
        public MusicPagedVm<AlbumCard> Albums { get; }
        public MusicPagedVm<ArtistCard> Artists { get; }

        /// <summary>The rows picked for this profile; null until loaded.</summary>
        public List<PickRow<AlbumCard>> Picks { get => picks; private set => Set(ref picks, value); }
        public string PicksError { get => picksError; private set => Set(ref picksError, value); }
        public bool PicksLoading { get => picksLoading; private set => Set(ref picksLoading, value); }

        /// <summary>Loads the first page of each tab, and the picks.</summary>
        public Task StartAsync() => Task.WhenAll(LoadPicksAsync(), Albums.LoadMoreAsync(), Artists.LoadMoreAsync());

        public async Task LoadPicksAsync()
        {
            PicksLoading = true;
            PicksError = null;
            try
            {
                var p = await api.MusicPicksAsync(LibraryId);
                Picks = p.Rows.Where(r => r.Items.Count > 0).ToList();
            }
            catch (Exception e) { PicksError = Friendly.Message(e); }
            finally { PicksLoading = false; }
        }
    }

    /// <summary>One album or one artist: loads once, with a plain error and a retry.</summary>
    public sealed class MusicDetailVm<T> : Observable where T : class
    {
        readonly Func<Task<T>> fetch;
        T value;
        string error;

        public MusicDetailVm(Func<Task<T>> fetch) => this.fetch = fetch ?? throw new ArgumentNullException(nameof(fetch));

        public T Value { get => value; private set => Set(ref this.value, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        public async Task StartAsync()
        {
            Error = null;
            try { Value = await fetch(); }
            catch (Exception e) { Error = Friendly.Message(e); }
        }
    }

    /// <summary>Asks the server for a queue and hands back what to play; the engine in App/Screens/Music plays it.</summary>
    public static class MusicQueues
    {
        public static async Task<MusicQueue> AlbumAsync(ApiClient api, string albumId, bool shuffle, string startTrackId = null)
            => await api.MusicQueueAsync(new MusicQueueRequest
            {
                AlbumId = albumId, Shuffle = shuffle ? (bool?)true : null, StartTrackId = startTrackId, Profile = MusicLogic.Profile(),
            });

        public static async Task<MusicQueue> PlaylistAsync(ApiClient api, string playlistId, bool shuffle, string startTrackId = null)
            => await api.MusicQueueAsync(new MusicQueueRequest
            {
                PlaylistId = playlistId, Shuffle = shuffle ? (bool?)true : null, StartTrackId = startTrackId, Profile = MusicLogic.Profile(),
            });

        public static async Task<MusicQueue> ArtistAsync(ApiClient api, string artistId, bool shuffle)
            => await api.MusicQueueAsync(new MusicQueueRequest
            {
                ArtistId = artistId, Shuffle = shuffle ? (bool?)true : null, Profile = MusicLogic.Profile(),
            });
    }
}
