using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// One library's grid: the filter and sort chips and cursor paging to the end (LibraryVm in Android's Vms.kt).
    /// The screen calls <see cref="StartAsync"/> once, <see cref="LoadMoreAsync"/> when the last rows come into view,
    /// and <see cref="ApplyFilter"/> / <see cref="ApplySort"/> from the chips.
    /// </summary>
    public sealed class LibraryVm : Observable
    {
        public const int PageSize = 60;
        /// <summary>Load the next page when the last card shown is within this many of the end.</summary>
        public const int PrefetchAhead = 12;

        readonly ApiClient api;
        readonly CursorPager<TitleCard> pager;
        string filter = "all";
        string sort = "title";
        bool loading;
        bool done;
        string error;
        string name;
        string kind;
        IReadOnlyList<Library> switcher = new List<Library>();
        IReadOnlyList<string> categories = new List<string>();
        IReadOnlyList<CategoryRef> pills = new List<CategoryRef>();

        public LibraryVm(ApiClient api, string libraryId)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            LibraryId = libraryId;
            pager = new CursorPager<TitleCard>(cursor => this.api.LibraryTitlesAsync(LibraryId, Filter, Sort, cursor, PageSize, categories: Categories));
        }

        public string LibraryId { get; }

        /// <summary>The titles loaded so far; the grid binds to it (cards are only ever added, or all cleared).</summary>
        public ObservableCollection<TitleCard> Items { get; } = new ObservableCollection<TitleCard>();

        public string Filter { get => filter; private set => Set(ref filter, value); }
        public string Sort { get => sort; private set => Set(ref sort, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public bool Done { get => done; private set => Set(ref done, value); }
        /// <summary>A plain sentence when the last load failed; null otherwise.</summary>
        public string Error { get => error; private set => Set(ref error, value); }
        public string Name { get => name; private set => Set(ref name, value); }
        public string Kind { get => kind; private set => Set(ref kind, value); }

        /// <summary>The video libraries, for the chips that switch between them (shown when there is more than one).</summary>
        public IReadOnlyList<Library> Switcher { get => switcher; private set => Set(ref switcher, value); }

        /// <summary>The filter chips. Binge ready and Returning describe shows; a film is neither.</summary>
        public IEnumerable<KeyValuePair<string, string>> Filters =>
            LibraryFilters.All.Where(f => Kind != "movies" || (f.Key != "binge-ready" && f.Key != "returning"));

        public IEnumerable<KeyValuePair<string, string>> Sorts => LibraryFilters.Sorts;

        /// <summary>The category pills picked: only titles in all of them.</summary>
        public IReadOnlyList<string> Categories { get => categories; private set => Set(ref categories, value); }

        /// <summary>The pills this library offers (genres, moods, where it's from).</summary>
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

        public bool IsEmpty => Items.Count == 0 && !Loading && Error == null;

        /// <summary>Loads the library's name and kind, then the first page.</summary>
        public async Task StartAsync()
        {
            try
            {
                var libraries = await api.LibraryListAsync();
                var mine = libraries.FirstOrDefault(l => l.Id == LibraryId);
                Name = mine?.Name;
                Kind = mine?.Kind;
                // a chip that doesn't apply to this kind can't stay selected
                if (Kind == "movies" && (Filter == "binge-ready" || Filter == "returning")) Filter = "all";
                Switcher = libraries.Where(l => l.Kind == "movies" || l.Kind == "shows" || l.Kind == "anime").ToList();
            }
            catch (Exception)
            {
                // the name is a nicety; the titles below show the real error
            }
            await LoadMoreAsync();
        }

        /// <summary>Reads the pills this library offers; the screen calls it after <see cref="StartAsync"/> (it needs the library's kind).</summary>
        public async Task LoadPillsAsync()
        {
            try { Pills = CategoryPills.Pills(await api.CategoriesAsync(Kind == "movies" ? "movies" : "shows").ConfigureAwait(false)); }
            catch (Exception) { /* no pills; the grid still works */ }
        }

        /// <summary>A pill: adds the category, or takes it away, and loads the list again.</summary>
        public Task ToggleCategory(string id)
        {
            Categories = CategoryPills.Toggled(Categories, id);
            return Reload();
        }

        public Task ClearCategories()
        {
            if (Categories.Count == 0) return Task.CompletedTask;
            Categories = new List<string>();
            return Reload();
        }

        public Task ApplyFilter(string value)
        {
            if (value == Filter) return Task.CompletedTask;
            Filter = value;
            return Reload();
        }

        public Task ApplySort(string value)
        {
            if (value == Sort) return Task.CompletedTask;
            Sort = value;
            return Reload();
        }

        Task Reload()
        {
            pager.Reset();
            Items.Clear();
            Done = false;
            Error = null;
            Loading = false;
            return LoadMoreAsync();
        }

        /// <summary>True when showing card number <paramref name="index"/> means the next page should be fetched.</summary>
        public bool NeedsMore(int index) => !Done && !Loading && Items.Count > 0 && index >= Items.Count - PrefetchAhead;

        /// <summary>Loads the next page (also the "Try again" after an error). Does nothing while a page is loading or at the end.</summary>
        public async Task LoadMoreAsync()
        {
            if (pager.Loading || pager.Done) return;
            Loading = true;
            Error = null;
            try
            {
                var added = await pager.LoadMoreAsync();
                if (added == null) return; // overtaken by a new filter: that load owns the flags now
                foreach (var c in added) Items.Add(c);
                Done = pager.Done;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
            }
            finally
            {
                // a reload started meanwhile has set Loading itself; only clear it when nothing newer is running
                if (!pager.Loading) Loading = false;
            }
        }
    }
}
