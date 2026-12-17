using System;
using System.Collections.ObjectModel;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// One photos library's timeline, paged to the end (PagedListVm of Android's Vms.kt). The grid and the full-screen viewer
    /// share one, so the viewer can carry on into pages the grid has not reached yet.
    /// </summary>
    public sealed class PhotosVm : Observable
    {
        public const int PageSize = 120;
        /// <summary>Load the next page when the photo shown is within this many of the end.</summary>
        public const int PrefetchAhead = 24;

        readonly CursorPager<PhotoCard> pager;
        bool loading;
        bool done;
        string error;

        public PhotosVm(ApiClient api, string libraryId)
        {
            if (api == null) throw new ArgumentNullException(nameof(api));
            LibraryId = libraryId;
            pager = new CursorPager<PhotoCard>(cursor => api.PhotosAsync(LibraryId, cursor, PageSize));
        }

        public string LibraryId { get; }
        public ObservableCollection<PhotoCard> Items { get; } = new ObservableCollection<PhotoCard>();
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
                foreach (var p in added) Items.Add(p);
                Done = pager.Done;
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { if (!pager.Loading) Loading = false; }
        }
    }
}
