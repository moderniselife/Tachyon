using Tachyon.Core.Playback;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class MyListTests
    {
        static string Cards(string prefix, int n, string next)
        {
            var items = string.Join(",", Enumerable.Range(1, n).Select(i => "{\"id\":\"" + prefix + i + "\",\"title\":\"" + prefix + i + "\",\"kind\":\"movie\"}"));
            return "{\"items\":[" + items + "],\"nextCursor\":" + (next == null ? "null" : "\"" + next + "\"") + "}";
        }

        [Fact]
        public async Task My_list_pages_to_the_end_with_the_cursor_and_limit()
        {
            var calls = 0;
            var h = new PathStub().On("GET", "/watchlist", s => ++calls == 1 ? Cards("a", 60, "c1") : Cards("b", 3, null))
                .On("GET", "/wanted", @"{""items"":[{""mediaType"":""tv"",""tmdbId"":8,""title"":""Soon""}]}")
                .On("GET", "/favorites", Cards("f", 2, null));
            var vm = new MyListVm(h.Api());
            await vm.StartAsync();
            Assert.Equal(60, vm.Saved.Items.Count);
            Assert.False(vm.Saved.Done);
            Assert.True(vm.Saved.NeedsMore(55));
            Assert.False(vm.Saved.NeedsMore(3));
            await vm.Saved.LoadMoreAsync();
            Assert.Equal(63, vm.Saved.Items.Count);
            Assert.True(vm.Saved.Done);
            var watch = h.To("GET", "/watchlist").ToList();
            Assert.Equal("?limit=60", watch[0].Uri.Query);
            Assert.Equal("?cursor=c1&limit=60", watch[1].Uri.Query);
            Assert.Equal("Soon", vm.Waiting.Single().Title);
            Assert.Equal(2, vm.Loved.Count);
        }

        [Fact]
        public async Task The_extras_failing_does_not_hide_the_list()
        {
            var h = new PathStub().On("GET", "/watchlist", Cards("a", 2, null));
            var vm = new MyListVm(h.Api());
            await vm.StartAsync();
            Assert.Equal(2, vm.Saved.Items.Count);
            Assert.Empty(vm.Waiting);
            Assert.Empty(vm.Loved);
            Assert.Null(vm.Saved.Error);
        }

        [Fact]
        public async Task A_failed_page_can_be_tried_again()
        {
            var calls = 0;
            var h = new PathStub().On("GET", "/watchlist", s => ++calls == 1 ? (System.Net.HttpStatusCode.InternalServerError, "{}") : (System.Net.HttpStatusCode.OK, Cards("a", 2, null)));
            var vm = new TitleListVm(c => h.Api().WatchlistAsync(c));
            await vm.StartAsync();
            Assert.Empty(vm.Items);
            Assert.NotNull(vm.Error);
            await vm.LoadMoreAsync();
            Assert.Equal(2, vm.Items.Count);
            Assert.Null(vm.Error);
        }

        [Fact]
        public async Task An_empty_list_says_so()
        {
            var h = new PathStub().On("GET", "/watchlist", Cards("a", 0, null));
            var vm = new TitleListVm(c => h.Api().WatchlistAsync(c));
            await vm.StartAsync();
            Assert.True(vm.IsEmpty);
        }

        [Fact]
        public async Task A_collection_loads_its_name_and_titles_and_plays_through_by_its_id()
        {
            var h = new PathStub()
                .On("GET", "/collections/c9", @"{""id"":""c9"",""name"":""Marvel"",""description"":""Heroes"",""count"":2}")
                .On("GET", "/collections/c9/titles", Cards("m", 2, null));
            var vm = new CollectionVm(h.Api(), "c9");
            await vm.StartAsync();
            Assert.Equal("Marvel", vm.Info.Name);
            Assert.Equal(2, vm.Titles.Items.Count);
            Assert.Equal("c9", vm.Queue(false).CollectionId);
            Assert.Null(vm.Queue(false).Shuffle);
            Assert.True(vm.Queue(true).Shuffle);
        }

        [Fact]
        public async Task A_collection_still_shows_its_titles_when_the_name_cannot_be_loaded()
        {
            var h = new PathStub().On("GET", "/collections/c9/titles", Cards("m", 2, null));
            var vm = new CollectionVm(h.Api(), "c9");
            await vm.StartAsync();
            Assert.Null(vm.Info);
            Assert.Equal(2, vm.Titles.Items.Count);
        }

        [Fact]
        public async Task Collections_search_and_sort_by_asking_the_server()
        {
            var h = new PathStub()
                .On("GET", "/collections", @"[{""id"":""c1"",""name"":""Marvel"",""count"":5,""art"":[{""poster"":""/a""},{""poster"":""/b""}]}]")
                .On("GET", "/charts", @"{""charts"":[{""id"":""n"",""name"":""N"",""items"":[{""rank"":1,""tmdbId"":1,""title"":""T""}]},{""id"":""e"",""name"":""E"",""items"":[]}]}");
            var vm = new CollectionsVm(h.Api());
            await vm.StartAsync();
            Assert.Equal(2, vm.Collections[0].Art.Count);
            Assert.Single(vm.Charts); // the empty chart is left out
            Assert.Single(vm.ChartsShown);
            await vm.SearchAsync("  marv ");
            Assert.Equal("?q=marv", h.To("GET", "/collections").Last().Uri.Query);
            Assert.Empty(vm.ChartsShown); // searching hides the charts
            await vm.SortByNameAsync(true);
            Assert.Equal("?q=marv&sort=name", h.To("GET", "/collections").Last().Uri.Query);
            var asked = h.Requests.Count;
            await vm.SortByNameAsync(true);
            await vm.SearchAsync("marv");
            Assert.Equal(asked, h.Requests.Count);
        }

        [Fact]
        public async Task The_collections_charts_failing_leaves_the_collections()
        {
            var h = new PathStub().On("GET", "/collections", "[]");
            var vm = new CollectionsVm(h.Api());
            await vm.StartAsync();
            Assert.Empty(vm.Charts);
            Assert.NotNull(vm.Collections);
            Assert.Null(vm.Error);
        }

        [Fact]
        public async Task Playlists_list_and_create()
        {
            var made = false;
            var h = new PathStub()
                .On("GET", "/playlists", s => made
                    ? @"[{""id"":""p1"",""name"":""Fri"",""count"":2,""durationMs"":4800000},{""id"":""p2"",""name"":""New one"",""count"":0}]"
                    : @"[{""id"":""p1"",""name"":""Fri"",""count"":2,""durationMs"":4800000}]")
                .On("POST", "/playlists", s => { made = true; return @"{""id"":""p2"",""name"":""New one""}"; });
            var vm = new PlaylistsVm(h.Api());
            await vm.StartAsync();
            Assert.Single(vm.Playlists);
            var id = await vm.CreateAsync("  New one ");
            Assert.Equal("p2", id);
            Assert.Equal(2, vm.Playlists.Count);
            Assert.Equal("{\"name\":\"New one\"}", h.To("POST", "/playlists").Single().Body);
            Assert.Null(await vm.CreateAsync("   ")); // a blank name asks nothing
            Assert.Single(h.To("POST", "/playlists"));
        }

        [Fact]
        public async Task A_playlist_loads_entries_removes_one_and_deletes()
        {
            var removed = false;
            var h = new PathStub()
                .On("GET", "/playlists/p1", s => removed
                    ? @"{""id"":""p1"",""name"":""Fri"",""count"":1,""items"":[{""itemId"":""i2"",""title"":{""id"":""t2"",""title"":""Two""}}]}"
                    : @"{""id"":""p1"",""name"":""Fri"",""count"":2,""durationMs"":4800000,""items"":[{""itemId"":""i1"",""title"":{""id"":""t1"",""title"":""One""}},{""itemId"":""i2"",""title"":{""id"":""t2"",""title"":""Two""}}]}")
                .On("DELETE", "/playlists/p1/items/i1", s => { removed = true; return null; })
                .On("DELETE", "/playlists/p1", s => null);
            var vm = new PlaylistVm(h.Api(), "p1");
            await vm.StartAsync();
            Assert.Equal(2, vm.Detail.Items.Count);
            Assert.Equal("i1", vm.Queue(false, "i1").StartItemId);
            Assert.Equal("p1", vm.Queue(true).PlaylistId);
            Assert.True(vm.Queue(true).Shuffle);
            await vm.RemoveAsync("i1");
            Assert.Single(vm.Detail.Items);
            Assert.True(await vm.DeleteAsync());
            Assert.Single(h.To("DELETE", "/playlists/p1"));
        }

        [Fact]
        public async Task A_playlist_that_cannot_be_deleted_says_why()
        {
            var h = new PathStub().On("DELETE", "/playlists/p1", @"{""error"":""Not yours.""}", System.Net.HttpStatusCode.Forbidden);
            var vm = new PlaylistVm(h.Api(), "p1");
            Assert.False(await vm.DeleteAsync());
            Assert.False(string.IsNullOrWhiteSpace(vm.Error));
        }

        [Theory]
        [InlineData(0L, null)]
        [InlineData(2700000L, "45 min")]
        [InlineData(4800000L, "1 h 20 min")]
        [InlineData(7200000L, "2 h")]
        [InlineData(1000L, "1 min")]
        public void A_runtime_reads_in_hours_and_minutes(long ms, string text) => Assert.Equal(text, ListsLogic.Runtime(ms));

        [Fact]
        public void Lines_under_collections_and_playlists()
        {
            Assert.Equal("1 title", ListsLogic.CollectionLine(new CollectionSummary { Count = 1 }));
            Assert.Equal("5 titles", ListsLogic.CollectionLine(new CollectionSummary { Count = 5 }));
            Assert.Equal("2 items · 1 h 20 min", ListsLogic.PlaylistLine(2, 4800000));
            Assert.Equal("0 items", ListsLogic.PlaylistLine(0, 0));
            Assert.Equal("No collection called \"marv\".", ListsLogic.EmptyCollections(" marv "));
            Assert.Equal("No collections yet.", ListsLogic.EmptyCollections(""));
            var ep = new TitleCard { Kind = "episode", ShowTitle = "Show", Title = "Pilot", Code = "S1E1" };
            Assert.Equal("Show", ListsLogic.EntryName(ep));
            Assert.Equal("S1E1  Pilot", ListsLogic.EntryLine(ep));
            Assert.Equal("Film", ListsLogic.EntryName(new TitleCard { Title = "Film", Meta = "2020" }));
            Assert.Equal("2020", ListsLogic.EntryLine(new TitleCard { Title = "Film", Meta = "2020" }));
        }
    }
}
