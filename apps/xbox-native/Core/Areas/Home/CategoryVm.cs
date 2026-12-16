using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>The Categories sheet: every category grouped, with a kind switch and a box to find one (CategorySheet in Categories.kt).</summary>
    public sealed class CategorySheetVm : Observable
    {
        readonly ApiClient api;
        HomeLoad state = HomeLoad.Loading;
        string kind = "all";
        string find = "";
        string error;
        List<CategoryGroup> groups = new List<CategoryGroup>();
        int generation;

        public CategorySheetVm(ApiClient api) { this.api = api; }

        public static readonly KeyValuePair<string, string>[] Kinds =
        {
            new KeyValuePair<string, string>("all", "Everything"),
            new KeyValuePair<string, string>("shows", "Shows"),
            new KeyValuePair<string, string>("movies", "Movies"),
        };

        public HomeLoad State { get => state; private set => Set(ref state, value); }
        public string Kind { get => kind; private set => Set(ref kind, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        public List<CategoryGroup> Groups { get => groups; private set => Set(ref groups, value); }
        public string Find { get => find; set => Set(ref find, value ?? ""); }

        public async Task LoadAsync(string newKind = null)
        {
            if (newKind != null) Kind = newKind;
            var mine = ++generation;
            State = HomeLoad.Loading;
            try
            {
                var g = await api.CategoriesAsync(kind).ConfigureAwait(false);
                if (mine != generation) return;
                Groups = g;
                State = HomeLoad.Ready;
            }
            catch (Exception e)
            {
                if (mine != generation) return;
                Error = Friendly.Message(e);
                State = HomeLoad.Failed;
            }
        }

        /// <summary>The groups with only the categories whose name has the typed text in it; groups left empty are dropped.</summary>
        public List<CategoryGroup> Filtered() => Filter(Groups, Find);

        public static List<CategoryGroup> Filter(IEnumerable<CategoryGroup> all, string text)
        {
            var q = (text ?? "").Trim().ToLowerInvariant();
            var result = new List<CategoryGroup>();
            foreach (var g in all)
            {
                var items = q.Length == 0 ? g.Items : g.Items.Where(i => (i.Name ?? "").ToLowerInvariant().Contains(q)).ToList();
                if (items.Count == 0) continue;
                result.Add(new CategoryGroup { Id = g.Id, Name = g.Name, Items = items });
            }
            return result;
        }

        /// <summary>The mood group shows no counts.</summary>
        public static bool ShowsCount(CategoryGroup g) => g.Id != "moods";
    }

    /// <summary>One category's page: what the library has, narrowed and sorted, and what it could ask for (CategoryVm in Categories.kt).</summary>
    public sealed class CategoryVm : Observable
    {
        public const int MoreLimit = 200;

        readonly ApiClient api;
        HomeLoad state = HomeLoad.Loading;
        CategoryPage page;
        string error;
        string kind = "all";
        string chip;
        string sort = "best";
        string cursor;
        bool loadingMore;
        List<TitleCard> more = new List<TitleCard>();
        HashSet<string> asked = new HashSet<string>();
        int generation;

        public CategoryVm(ApiClient api, string id) { this.api = api; Id = id; }

        public string Id { get; }
        public HomeLoad State { get => state; private set => Set(ref state, value); }
        public CategoryPage Page { get => page; private set => Set(ref page, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        public string Kind { get => kind; private set => Set(ref kind, value); }
        public string Chip { get => chip; private set => Set(ref chip, value); }
        public string Sort { get => sort; private set => Set(ref sort, value); }
        public string Cursor { get => cursor; private set => Set(ref cursor, value); }
        public bool LoadingMore { get => loadingMore; private set => Set(ref loadingMore, value); }
        public List<TitleCard> More { get => more; private set => Set(ref more, value); }

        /// <summary>Every card so far: the first page and what "Show more" added.</summary>
        public List<TitleCard> Items => (Page?.Items ?? new List<TitleCard>()).Concat(More).ToList();

        public static string RequestKey(RequestSuggestion r) => r.MediaType + "-" + r.TmdbId;
        public bool IsAsked(RequestSuggestion r) => r.Requested || asked.Contains(RequestKey(r));

        /// <summary>The label of the "Show more" button.</summary>
        public string MoreLabel => LoadingMore ? "Loading…"
            : Page != null && Page.LibraryCount - Items.Count <= MoreLimit ? "Show all " + Page.LibraryCount : "Show more";

        public async Task RefreshAsync()
        {
            var mine = ++generation;
            if (state == HomeLoad.Failed) State = HomeLoad.Loading;
            try
            {
                var p = await api.CategoryAsync(Id, kind, chip, sort).ConfigureAwait(false);
                if (mine != generation) return;
                More = new List<TitleCard>();
                Page = p;
                Cursor = p.NextCursor;
                Error = null;
                State = HomeLoad.Ready;
            }
            catch (Exception e)
            {
                if (mine != generation) return;
                Error = Friendly.Message(e);
                State = HomeLoad.Failed;
            }
        }

        public Task PickKindAsync(string k) { Kind = k; return RefreshAsync(); }
        /// <summary>A narrowing chip; picking the one already on turns it off.</summary>
        public Task PickChipAsync(string id) { Chip = id == chip ? null : id; return RefreshAsync(); }
        public Task PickSortAsync(string s) { Sort = s; return RefreshAsync(); }

        public async Task LoadMoreAsync()
        {
            var c = cursor;
            if (c == null || loadingMore) return;
            LoadingMore = true;
            var mine = generation;
            try
            {
                var p = await api.CategoryAsync(Id, kind, chip, sort, MoreLimit, c).ConfigureAwait(false);
                if (mine != generation) return;
                More = More.Concat(p.Items).ToList();
                Cursor = p.NextCursor;
            }
            catch (Exception)
            {
                // the button stays, so it can be pressed again
            }
            finally { LoadingMore = false; }
        }

        /// <summary>Asks for a title the library doesn't have; true when the server took it.</summary>
        public async Task<bool> RequestAsync(RequestSuggestion r)
        {
            try
            {
                await api.AskForTitleAsync(r.MediaType, r.TmdbId).ConfigureAwait(false);
                asked.Add(RequestKey(r));
                OnAsked();
                return true;
            }
            catch (Exception) { return false; }
        }

        public event Action AskedChanged;
        void OnAsked() => AskedChanged?.Invoke();
    }
}
